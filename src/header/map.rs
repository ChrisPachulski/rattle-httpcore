use std::fmt;
use std::iter::FusedIterator;
use std::ops::Index;

use super::{HeaderName, HeaderValue};

/// A map from names to one or more values each, as `http::HeaderMap` with `HeaderValue`s.
///
/// Names keep the order in which they came, except that `remove` puts the last name in the place of
/// the one that goes. A message has few names, so they are looked up one by one.
#[derive(Clone, Default)]
pub struct HeaderMap {
    entries: Vec<Bucket>,
}

#[derive(Clone)]
struct Bucket {
    name: HeaderName,
    value: HeaderValue,
    /// The values after the first.
    more: Vec<HeaderValue>,
}

/// How many different names fit, as in the `http` crate.
const MAX_NAMES: usize = 24576;

/// What a value can be looked up by.
pub trait AsHeaderName {
    #[doc(hidden)]
    fn find_in(&self, map: &HeaderMap) -> Option<usize>;

    #[doc(hidden)]
    fn key_text(&self) -> &str;
}

/// What a value can be stored under.
pub trait IntoHeaderName {
    #[doc(hidden)]
    fn into_header_name(self) -> HeaderName;
}

impl AsHeaderName for HeaderName {
    fn find_in(&self, map: &HeaderMap) -> Option<usize> {
        map.entries.iter().position(|entry| entry.name == *self)
    }

    fn key_text(&self) -> &str {
        self.as_str()
    }
}

impl AsHeaderName for &HeaderName {
    fn find_in(&self, map: &HeaderMap) -> Option<usize> {
        map.entries.iter().position(|entry| entry.name == **self)
    }

    fn key_text(&self) -> &str {
        self.as_str()
    }
}

/// In any case. What is no name is never found.
fn find_text(map: &HeaderMap, name: &str) -> Option<usize> {
    map.entries
        .iter()
        .position(|entry| entry.name.as_str().eq_ignore_ascii_case(name))
}

impl AsHeaderName for &str {
    fn find_in(&self, map: &HeaderMap) -> Option<usize> {
        find_text(map, self)
    }

    fn key_text(&self) -> &str {
        self
    }
}

impl AsHeaderName for String {
    fn find_in(&self, map: &HeaderMap) -> Option<usize> {
        find_text(map, self.as_str())
    }

    fn key_text(&self) -> &str {
        self.as_str()
    }
}

impl AsHeaderName for &String {
    fn find_in(&self, map: &HeaderMap) -> Option<usize> {
        find_text(map, self.as_str())
    }

    fn key_text(&self) -> &str {
        self.as_str()
    }
}

impl IntoHeaderName for HeaderName {
    fn into_header_name(self) -> HeaderName {
        self
    }
}

impl IntoHeaderName for &HeaderName {
    fn into_header_name(self) -> HeaderName {
        self.clone()
    }
}

/// Panics if it is no header's name.
impl IntoHeaderName for &'static str {
    fn into_header_name(self) -> HeaderName {
        HeaderName::from_bytes(self.as_bytes()).expect("static str is invalid name")
    }
}

impl HeaderMap {
    pub fn new() -> HeaderMap {
        HeaderMap {
            entries: Vec::new(),
        }
    }

    pub fn with_capacity(names: usize) -> HeaderMap {
        HeaderMap {
            entries: Vec::with_capacity(names),
        }
    }

    pub fn reserve(&mut self, names: usize) {
        self.entries.reserve(names);
    }

    /// The number of values.
    pub fn len(&self) -> usize {
        self.entries.iter().map(|entry| 1 + entry.more.len()).sum()
    }

    /// The number of names.
    pub fn keys_len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// The first value of a name.
    pub fn get<K: AsHeaderName>(&self, name: K) -> Option<&HeaderValue> {
        let at = name.find_in(self)?;
        Some(&self.entries[at].value)
    }

    pub fn get_mut<K: AsHeaderName>(&mut self, name: K) -> Option<&mut HeaderValue> {
        let at = name.find_in(self)?;
        Some(&mut self.entries[at].value)
    }

    /// All values of a name, in the order they came.
    pub fn get_all<K: AsHeaderName>(&self, name: K) -> GetAll<'_> {
        GetAll {
            bucket: name.find_in(self).map(|at| &self.entries[at]),
        }
    }

    pub fn contains_key<K: AsHeaderName>(&self, name: K) -> bool {
        name.find_in(self).is_some()
    }

    /// Every value with its name. The values of a name come one after the other.
    pub fn iter(&self) -> Iter<'_> {
        Iter {
            entries: self.entries.iter(),
            current: None,
        }
    }

    pub fn iter_mut(&mut self) -> IterMut<'_> {
        IterMut {
            entries: self.entries.iter_mut(),
            current: None,
        }
    }

    pub fn keys(&self) -> Keys<'_> {
        Keys {
            entries: self.entries.iter(),
        }
    }

    pub fn values(&self) -> Values<'_> {
        Values { all: self.iter() }
    }

    pub fn values_mut(&mut self) -> ValuesMut<'_> {
        ValuesMut {
            all: self.iter_mut(),
        }
    }

    /// Takes everything out. Only the first value of a name comes with it.
    pub fn drain(&mut self) -> Drain {
        std::mem::take(self).into_iter()
    }

    pub fn entry<K: IntoHeaderName>(&mut self, name: K) -> Entry<'_> {
        let name = name.into_header_name();
        match name.find_in(self) {
            Some(at) => Entry::Occupied(OccupiedEntry { map: self, at }),
            None => Entry::Vacant(VacantEntry { map: self, name }),
        }
    }

    /// Replaces all values of a name, and gives the first of them.
    pub fn insert<K: IntoHeaderName>(
        &mut self,
        name: K,
        value: HeaderValue,
    ) -> Option<HeaderValue> {
        self.try_insert(name, value)
            .expect("size overflows MAX_SIZE")
    }

    pub fn try_insert<K: IntoHeaderName>(
        &mut self,
        name: K,
        value: HeaderValue,
    ) -> Result<Option<HeaderValue>, MaxSizeReached> {
        let name = name.into_header_name();
        match name.find_in(self) {
            Some(at) => {
                let entry = &mut self.entries[at];
                entry.more.clear();
                Ok(Some(std::mem::replace(&mut entry.value, value)))
            }
            None => {
                self.push(name, value)?;
                Ok(None)
            }
        }
    }

    /// Adds a value. Gives whether the name had one before.
    pub fn append<K: IntoHeaderName>(&mut self, name: K, value: HeaderValue) -> bool {
        self.try_append(name, value)
            .expect("size overflows MAX_SIZE")
    }

    pub fn try_append<K: IntoHeaderName>(
        &mut self,
        name: K,
        value: HeaderValue,
    ) -> Result<bool, MaxSizeReached> {
        let name = name.into_header_name();
        match name.find_in(self) {
            Some(at) => {
                self.entries[at].more.push(value);
                Ok(true)
            }
            None => {
                self.push(name, value)?;
                Ok(false)
            }
        }
    }

    fn push(&mut self, name: HeaderName, value: HeaderValue) -> Result<(), MaxSizeReached> {
        if self.entries.len() >= MAX_NAMES {
            return Err(MaxSizeReached(()));
        }
        self.entries.push(Bucket {
            name,
            value,
            more: Vec::new(),
        });
        Ok(())
    }

    /// Keeps the values for which `keep` returns true.
    pub fn retain<F: FnMut(&HeaderName, &mut HeaderValue) -> bool>(&mut self, mut keep: F) {
        let mut at = 0;
        while at < self.entries.len() {
            let entry = &mut self.entries[at];
            let keeps_first = keep(&entry.name, &mut entry.value);
            let name = &entry.name;
            entry.more.retain_mut(|value| keep(name, value));
            if keeps_first {
                at += 1;
            } else if entry.more.is_empty() {
                self.entries.swap_remove(at);
            } else {
                entry.value = entry.more.remove(0);
                at += 1;
            }
        }
    }

    /// Takes a name and all its values out, and gives the first of them.
    pub fn remove<K: AsHeaderName>(&mut self, name: K) -> Option<HeaderValue> {
        let at = name.find_in(self)?;
        Some(self.entries.swap_remove(at).value)
    }
}

/// Equal if each name has the same values in the same order.
impl PartialEq for HeaderMap {
    fn eq(&self, other: &HeaderMap) -> bool {
        self.entries.len() == other.entries.len()
            && self.entries.iter().all(|a| match a.name.find_in(other) {
                Some(at) => {
                    let b = &other.entries[at];
                    a.value == b.value && a.more == b.more
                }
                None => false,
            })
    }
}

impl Eq for HeaderMap {}

impl fmt::Debug for HeaderMap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl<K: AsHeaderName> Index<K> for HeaderMap {
    type Output = HeaderValue;

    fn index(&self, name: K) -> &HeaderValue {
        match name.find_in(self) {
            Some(at) => &self.entries[at].value,
            None => panic!("no entry found for key {:?}", name.key_text()),
        }
    }
}

/// Appends.
impl Extend<(HeaderName, HeaderValue)> for HeaderMap {
    fn extend<I: IntoIterator<Item = (HeaderName, HeaderValue)>>(&mut self, all: I) {
        for (name, value) in all {
            self.append(name, value);
        }
    }
}

/// The first value of a name replaces those that are here, and each without a name goes after it.
/// `map.extend(other_map)` is this one.
impl Extend<(Option<HeaderName>, HeaderValue)> for HeaderMap {
    fn extend<I: IntoIterator<Item = (Option<HeaderName>, HeaderValue)>>(&mut self, all: I) {
        let mut last: Option<usize> = None;
        for (name, value) in all {
            match (name, last) {
                (Some(name), _) => {
                    let found = name.find_in(self);
                    self.insert(name, value);
                    last = Some(found.unwrap_or(self.entries.len() - 1));
                }
                (None, Some(at)) => self.entries[at].more.push(value),
                (None, None) => panic!("expected a header name, but got None"),
            }
        }
    }
}

/// Appends.
impl FromIterator<(HeaderName, HeaderValue)> for HeaderMap {
    fn from_iter<I: IntoIterator<Item = (HeaderName, HeaderValue)>>(all: I) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in all {
            map.append(name, value);
        }
        map
    }
}

impl IntoIterator for HeaderMap {
    type Item = (Option<HeaderName>, HeaderValue);
    type IntoIter = IntoIter;

    /// Only the first value of a name comes with it.
    fn into_iter(self) -> IntoIter {
        IntoIter {
            entries: self.entries.into_iter(),
            more: Vec::new().into_iter(),
        }
    }
}

impl<'a> IntoIterator for &'a HeaderMap {
    type Item = (&'a HeaderName, &'a HeaderValue);
    type IntoIter = Iter<'a>;

    fn into_iter(self) -> Iter<'a> {
        self.iter()
    }
}

impl<'a> IntoIterator for &'a mut HeaderMap {
    type Item = (&'a HeaderName, &'a mut HeaderValue);
    type IntoIter = IterMut<'a>;

    fn into_iter(self) -> IterMut<'a> {
        self.iter_mut()
    }
}

/// See `HeaderMap::drain`.
pub type Drain = IntoIter;

pub struct IntoIter {
    entries: std::vec::IntoIter<Bucket>,
    more: std::vec::IntoIter<HeaderValue>,
}

impl Iterator for IntoIter {
    type Item = (Option<HeaderName>, HeaderValue);

    fn next(&mut self) -> Option<(Option<HeaderName>, HeaderValue)> {
        if let Some(value) = self.more.next() {
            return Some((None, value));
        }
        let entry = self.entries.next()?;
        self.more = entry.more.into_iter();
        Some((Some(entry.name), entry.value))
    }
}

#[derive(Clone)]
pub struct Iter<'a> {
    entries: std::slice::Iter<'a, Bucket>,
    current: Option<(&'a HeaderName, std::slice::Iter<'a, HeaderValue>)>,
}

impl<'a> Iterator for Iter<'a> {
    type Item = (&'a HeaderName, &'a HeaderValue);

    fn next(&mut self) -> Option<(&'a HeaderName, &'a HeaderValue)> {
        if let Some((name, more)) = &mut self.current
            && let Some(value) = more.next()
        {
            return Some((*name, value));
        }
        let entry = self.entries.next()?;
        self.current = Some((&entry.name, entry.more.iter()));
        Some((&entry.name, &entry.value))
    }
}

pub struct IterMut<'a> {
    entries: std::slice::IterMut<'a, Bucket>,
    current: Option<(&'a HeaderName, std::slice::IterMut<'a, HeaderValue>)>,
}

impl<'a> Iterator for IterMut<'a> {
    type Item = (&'a HeaderName, &'a mut HeaderValue);

    fn next(&mut self) -> Option<(&'a HeaderName, &'a mut HeaderValue)> {
        if let Some((name, more)) = &mut self.current
            && let Some(value) = more.next()
        {
            return Some((*name, value));
        }
        let Bucket { name, value, more } = self.entries.next()?;
        let name: &'a HeaderName = name;
        self.current = Some((name, more.iter_mut()));
        Some((name, value))
    }
}

#[derive(Clone)]
pub struct Keys<'a> {
    entries: std::slice::Iter<'a, Bucket>,
}

impl<'a> Iterator for Keys<'a> {
    type Item = &'a HeaderName;

    fn next(&mut self) -> Option<&'a HeaderName> {
        Some(&self.entries.next()?.name)
    }
}

#[derive(Clone)]
pub struct Values<'a> {
    all: Iter<'a>,
}

impl<'a> Iterator for Values<'a> {
    type Item = &'a HeaderValue;

    fn next(&mut self) -> Option<&'a HeaderValue> {
        Some(self.all.next()?.1)
    }
}

pub struct ValuesMut<'a> {
    all: IterMut<'a>,
}

impl<'a> Iterator for ValuesMut<'a> {
    type Item = &'a mut HeaderValue;

    fn next(&mut self) -> Option<&'a mut HeaderValue> {
        Some(self.all.next()?.1)
    }
}

/// See `HeaderMap::get_all`.
#[derive(Clone)]
pub struct GetAll<'a> {
    bucket: Option<&'a Bucket>,
}

impl<'a> GetAll<'a> {
    pub fn iter(&self) -> ValueIter<'a> {
        match self.bucket {
            Some(entry) => ValueIter {
                first: Some(&entry.value),
                more: entry.more.iter(),
            },
            None => ValueIter {
                first: None,
                more: [].iter(),
            },
        }
    }
}

impl<'a> IntoIterator for GetAll<'a> {
    type Item = &'a HeaderValue;
    type IntoIter = ValueIter<'a>;

    fn into_iter(self) -> ValueIter<'a> {
        self.iter()
    }
}

impl<'a> IntoIterator for &GetAll<'a> {
    type Item = &'a HeaderValue;
    type IntoIter = ValueIter<'a>;

    fn into_iter(self) -> ValueIter<'a> {
        self.iter()
    }
}

#[derive(Clone)]
pub struct ValueIter<'a> {
    first: Option<&'a HeaderValue>,
    more: std::slice::Iter<'a, HeaderValue>,
}

impl<'a> Iterator for ValueIter<'a> {
    type Item = &'a HeaderValue;

    fn next(&mut self) -> Option<&'a HeaderValue> {
        match self.first.take() {
            Some(value) => Some(value),
            None => self.more.next(),
        }
    }
}

impl DoubleEndedIterator for ValueIter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        match self.more.next_back() {
            Some(value) => Some(value),
            None => self.first.take(),
        }
    }
}

impl FusedIterator for ValueIter<'_> {}

pub struct ValueIterMut<'a> {
    first: Option<&'a mut HeaderValue>,
    more: std::slice::IterMut<'a, HeaderValue>,
}

impl<'a> Iterator for ValueIterMut<'a> {
    type Item = &'a mut HeaderValue;

    fn next(&mut self) -> Option<&'a mut HeaderValue> {
        match self.first.take() {
            Some(value) => Some(value),
            None => self.more.next(),
        }
    }
}

/// See `HeaderMap::entry`.
pub enum Entry<'a> {
    Occupied(OccupiedEntry<'a>),
    Vacant(VacantEntry<'a>),
}

pub struct OccupiedEntry<'a> {
    map: &'a mut HeaderMap,
    at: usize,
}

pub struct VacantEntry<'a> {
    map: &'a mut HeaderMap,
    name: HeaderName,
}

impl<'a> Entry<'a> {
    pub fn or_insert(self, value: HeaderValue) -> &'a mut HeaderValue {
        self.or_insert_with(|| value)
    }

    pub fn or_insert_with<F: FnOnce() -> HeaderValue>(self, make: F) -> &'a mut HeaderValue {
        match self {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(make()),
        }
    }

    pub fn key(&self) -> &HeaderName {
        match self {
            Entry::Occupied(entry) => entry.key(),
            Entry::Vacant(entry) => entry.key(),
        }
    }
}

impl<'a> VacantEntry<'a> {
    pub fn key(&self) -> &HeaderName {
        &self.name
    }

    pub fn insert(self, value: HeaderValue) -> &'a mut HeaderValue {
        let map = self.map;
        map.push(self.name, value).expect("size overflows MAX_SIZE");
        let at = map.entries.len() - 1;
        &mut map.entries[at].value
    }
}

impl<'a> OccupiedEntry<'a> {
    pub fn key(&self) -> &HeaderName {
        &self.map.entries[self.at].name
    }

    pub fn get(&self) -> &HeaderValue {
        &self.map.entries[self.at].value
    }

    pub fn get_mut(&mut self) -> &mut HeaderValue {
        &mut self.map.entries[self.at].value
    }

    pub fn into_mut(self) -> &'a mut HeaderValue {
        &mut self.map.entries[self.at].value
    }

    /// Replaces all values, and gives the first of them.
    pub fn insert(&mut self, value: HeaderValue) -> HeaderValue {
        let entry = &mut self.map.entries[self.at];
        entry.more.clear();
        std::mem::replace(&mut entry.value, value)
    }

    pub fn append(&mut self, value: HeaderValue) {
        self.map.entries[self.at].more.push(value);
    }

    /// Takes the name and all its values out, and gives the first of them.
    pub fn remove(self) -> HeaderValue {
        self.map.entries.swap_remove(self.at).value
    }

    pub fn iter(&self) -> ValueIter<'_> {
        GetAll {
            bucket: Some(&self.map.entries[self.at]),
        }
        .iter()
    }

    pub fn iter_mut(&mut self) -> ValueIterMut<'_> {
        let entry = &mut self.map.entries[self.at];
        ValueIterMut {
            first: Some(&mut entry.value),
            more: entry.more.iter_mut(),
        }
    }
}

/// The map has no room for another name.
pub struct MaxSizeReached(());

impl fmt::Debug for MaxSizeReached {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MaxSizeReached")
    }
}

impl fmt::Display for MaxSizeReached {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("max size reached")
    }
}

impl std::error::Error for MaxSizeReached {}

#[cfg(test)]
mod tests {
    use super::super::*;

    fn v(text: &str) -> HeaderValue {
        HeaderValue::from_str(text).unwrap()
    }

    fn shown(map: &HeaderMap) -> String {
        let mut out = String::new();
        for (name, value) in map {
            out.push_str(format!("{}={} ", name, value.to_str().unwrap()).as_str());
        }
        out
    }

    #[test]
    fn insert_append_remove_and_order() {
        let mut map = HeaderMap::new();
        assert!(!map.append("B", v("1")));
        assert!(map.append("b", v("2")));
        map.insert(ACCEPT, v("3"));
        map.insert("c", v("4"));
        assert_eq!(shown(&map), "b=1 b=2 accept=3 c=4 ");
        assert_eq!((map.len(), map.keys_len()), (4, 3));
        assert_eq!(map.insert("b", v("5")), Some(v("1")));
        assert_eq!(shown(&map), "b=5 accept=3 c=4 ");
        assert_eq!(map.remove("B"), Some(v("5")));
        assert_eq!(shown(&map), "c=4 accept=3 ");
        assert_eq!(map["Accept"], "3");
        assert_eq!(map.get("not a name"), None);
        assert_eq!(map.remove("b"), None);
    }

    #[test]
    fn extend_replaces_by_map_and_appends_by_pairs() {
        let mut map = HeaderMap::new();
        map.append("a", v("1"));
        map.append("a", v("2"));
        let mut other = HeaderMap::new();
        other.append("a", v("3"));
        other.append("a", v("4"));
        other.append("b", v("5"));
        let mut appended = map.clone();
        map.extend(other.clone());
        assert_eq!(shown(&map), "a=3 a=4 b=5 ");
        assert_eq!(map, other);
        appended.extend([(HeaderName::from_static("a"), v("3"))]);
        assert_eq!(shown(&appended), "a=1 a=2 a=3 ");
        assert!(appended != map);
    }

    #[test]
    fn entries_and_views() {
        let mut map = HeaderMap::new();
        map.entry("a").or_insert(v("1"));
        map.entry("a").or_insert(v("2"));
        if let Entry::Occupied(mut entry) = map.entry("a") {
            entry.append(v("3"));
            for value in entry.iter_mut() {
                *value = v(format!("{}!", value.to_str().unwrap()).as_str());
            }
        }
        let all: Vec<&str> = map
            .get_all("a")
            .iter()
            .map(|v| v.to_str().unwrap())
            .collect();
        assert_eq!(all, vec!["1!", "3!"]);
        assert_eq!(map.get_all("a").iter().next_back(), Some(&v("3!")));
        assert_eq!(map.get_all("b").iter().count(), 0);
        for value in map.values_mut() {
            *value = v("x");
        }
        assert_eq!(map.values().count(), 2);
        assert_eq!(format!("{:?}", map), "{\"a\": \"x\", \"a\": \"x\"}");
        let drained: Vec<bool> = map.drain().map(|(name, _)| name.is_some()).collect();
        assert_eq!(drained, vec![true, false]);
        assert!(map.is_empty());
    }
}

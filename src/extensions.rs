use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;

/// Values of any types, at most one of each, that travel with a request or a response.
#[derive(Default)]
pub struct Extensions {
    /// Most messages carry none, so the map is made at the first one.
    map: Option<Box<HashMap<TypeId, Box<dyn Stored>>>>,
}

trait Stored: Any + Send + Sync {
    fn clone_box(&self) -> Box<dyn Stored>;
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn into_any(self: Box<Self>) -> Box<dyn Any>;
}

impl<T: Any + Clone + Send + Sync> Stored for T {
    fn clone_box(&self) -> Box<dyn Stored> {
        Box::new(self.clone())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

fn unboxed<T: Any>(stored: Option<Box<dyn Stored>>) -> Option<T> {
    match stored?.into_any().downcast::<T>() {
        Ok(value) => Some(*value),
        Err(_) => None,
    }
}

impl Extensions {
    pub fn new() -> Extensions {
        Extensions { map: None }
    }

    /// Gives the value that this one replaces.
    pub fn insert<T: Any + Clone + Send + Sync>(&mut self, value: T) -> Option<T> {
        let mut map = match self.map.take() {
            Some(map) => map,
            None => Box::new(HashMap::new()),
        };
        let old = map.insert(TypeId::of::<T>(), Box::new(value));
        self.map = Some(map);
        unboxed(old)
    }

    pub fn get<T: Any + Send + Sync>(&self) -> Option<&T> {
        let stored = self.map.as_ref()?.get(&TypeId::of::<T>())?;
        (**stored).as_any().downcast_ref::<T>()
    }

    pub fn get_mut<T: Any + Send + Sync>(&mut self) -> Option<&mut T> {
        let stored = self.map.as_mut()?.get_mut(&TypeId::of::<T>())?;
        (**stored).as_any_mut().downcast_mut::<T>()
    }

    pub fn get_or_insert_with<T, F>(&mut self, make: F) -> &mut T
    where
        T: Any + Clone + Send + Sync,
        F: FnOnce() -> T,
    {
        if self.get::<T>().is_none() {
            self.insert(make());
        }
        self.get_mut::<T>().expect("it was just inserted")
    }

    pub fn remove<T: Any + Send + Sync>(&mut self) -> Option<T> {
        unboxed(self.map.as_mut()?.remove(&TypeId::of::<T>()))
    }

    pub fn clear(&mut self) {
        self.map = None;
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn len(&self) -> usize {
        match &self.map {
            Some(map) => map.len(),
            None => 0,
        }
    }

    /// Takes all of `other`, whose values replace those of the same type here.
    pub fn extend(&mut self, other: Extensions) {
        match (&mut self.map, other.map) {
            (_, None) => {}
            (Some(map), Some(more)) => {
                for (id, value) in *more {
                    map.insert(id, value);
                }
            }
            (map, Some(more)) => *map = Some(more),
        }
    }
}

impl Clone for Extensions {
    fn clone(&self) -> Extensions {
        let Some(from) = &self.map else {
            return Extensions::new();
        };
        let mut map: HashMap<TypeId, Box<dyn Stored>> = HashMap::new();
        for (id, value) in from.iter() {
            map.insert(*id, (**value).clone_box());
        }
        Extensions {
            map: Some(Box::new(map)),
        }
    }
}

/// Only how many there are: the names of their types would need a bound on every type.
impl fmt::Debug for Extensions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Extensions({})", self.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, PartialEq)]
    struct Name(String);

    #[test]
    fn one_value_of_each_type() {
        let mut all = Extensions::new();
        assert!(all.is_empty());
        assert_eq!(all.insert(5i32), None);
        assert_eq!(all.insert(Name("a".to_string())), None);
        assert_eq!(all.insert(6i32), Some(5));
        let copy = all.clone();
        assert_eq!(all.remove::<i32>(), Some(6));
        assert_eq!(all.get::<i32>(), None);
        assert_eq!(copy.get::<i32>(), Some(&6));
        if let Some(name) = all.get_mut::<Name>() {
            name.0.push('b');
        }
        assert_eq!(all.get::<Name>(), Some(&Name("ab".to_string())));
        assert_eq!(copy.get::<Name>(), Some(&Name("a".to_string())));
        *all.get_or_insert_with(|| 1u8) += 1;
        assert_eq!(all.get::<u8>(), Some(&2));
        let mut other = copy.clone();
        other.extend(all);
        assert_eq!((other.len(), other.get::<u8>()), (3, Some(&2)));
    }
}

//! Header names, values, and the map from one to the other.

mod map;
#[cfg(all(target_os = "linux", target_env = ""))]
mod name;
#[cfg(not(all(target_os = "linux", target_env = "")))]
#[path = "plain/header/name.rs"]
mod name;
#[cfg(all(target_os = "linux", target_env = ""))]
mod value;
#[cfg(not(all(target_os = "linux", target_env = "")))]
#[path = "plain/header/value.rs"]
mod value;

pub use map::{
    AsHeaderName, Drain, Entry, GetAll, HeaderMap, IntoHeaderName, IntoIter, Iter, IterMut, Keys,
    MaxSizeReached, OccupiedEntry, VacantEntry, ValueIter, ValueIterMut, Values, ValuesMut,
};
pub use name::*;
pub(crate) use value::is_valid as is_valid_value_byte;
pub use value::{HeaderValue, InvalidHeaderValue, ToStrError};

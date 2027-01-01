//! What the builders and the tuples of a server's responses accept for each part of a message.

use crate::error::Result;
use crate::header::{HeaderName, HeaderValue};
use crate::method::Method;
use crate::status::StatusCode;
use crate::uri::{Authority, PathAndQuery, Scheme, Uri};

/// A value that can become a `T`, or fail to. It stands for `TryInto<T>` with an error that is
/// `Into<Error>`: in Rattle a type has no `TryInto` itself.
pub trait IntoPart<T> {
    fn into_part(self) -> Result<T>;
}

macro_rules! into_part {
    ($($target:ident: $($from:ty)*, or $($checked:ty)*;)*) => {
        $(
            impl IntoPart<$target> for $target {
                fn into_part(self) -> Result<$target> {
                    Ok(self)
                }
            }

            impl IntoPart<$target> for &$target {
                fn into_part(self) -> Result<$target> {
                    Ok(self.clone())
                }
            }

            $(
                impl IntoPart<$target> for $from {
                    fn into_part(self) -> Result<$target> {
                        Ok($target::from(self))
                    }
                }
            )*

            $(
                impl IntoPart<$target> for $checked {
                    fn into_part(self) -> Result<$target> {
                        Ok($target::try_from(self)?)
                    }
                }
            )*
        )*
    };
}

into_part! {
    Method:, or &str &[u8];
    StatusCode:, or u16 &str &[u8];
    HeaderName:, or &str &String String &[u8] Vec<u8>;
    HeaderValue:
        HeaderName u16 i16 u32 i32 u64 i64 usize isize,
        or &str &String String &[u8] Vec<u8>;
    Uri: Authority PathAndQuery, or &str &String String &[u8] Vec<u8>;
    Scheme:, or &str &String String &[u8] Vec<u8>;
    Authority:, or &str &String String &[u8] Vec<u8>;
    PathAndQuery:, or &str &String String &[u8] Vec<u8>;
}

//! Message bodies: the `Body` trait of `http-body`, and parts of `http-body-util`.
//!
//! Bodies carry [`Bytes`]; the original is generic over the buffer. Where the original projects a
//! pin into a generic body, these box it.

use std::convert::Infallible;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use crate::bytes::Bytes;
use crate::header::HeaderMap;
use crate::{BoxError, Request, Response};

/// Data and trailers that arrive piece by piece.
pub trait Body {
    type Data;
    type Error;

    /// The next piece. None is the end.
    #[allow(clippy::type_complexity)]
    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>>;

    /// True only if `poll_frame` would give None.
    fn is_end_stream(&self) -> bool {
        false
    }

    /// How much data is still to come.
    fn size_hint(&self) -> SizeHint {
        SizeHint::new()
    }
}

/// Bounds on the bytes that are left in a body.
#[derive(Debug, Default, Clone, Copy)]
pub struct SizeHint {
    lower: u64,
    upper: Option<u64>,
}

impl SizeHint {
    pub fn new() -> SizeHint {
        SizeHint {
            lower: 0,
            upper: None,
        }
    }

    pub fn with_exact(size: u64) -> SizeHint {
        SizeHint {
            lower: size,
            upper: Some(size),
        }
    }

    pub fn lower(&self) -> u64 {
        self.lower
    }

    pub fn upper(&self) -> Option<u64> {
        self.upper
    }

    /// The size if both bounds are the same.
    pub fn exact(&self) -> Option<u64> {
        if self.upper == Some(self.lower) {
            self.upper
        } else {
            None
        }
    }

    pub fn set_lower(&mut self, size: u64) {
        assert!(size <= self.upper.unwrap_or(u64::MAX));
        self.lower = size;
    }

    pub fn set_upper(&mut self, size: u64) {
        assert!(size >= self.lower, "`value` is less than than `lower`");
        self.upper = Some(size);
    }

    pub fn set_exact(&mut self, size: u64) {
        self.lower = size;
        self.upper = Some(size);
    }
}

/// A piece of a body: data, or the trailers at its end.
#[derive(Debug)]
pub struct Frame<T>(Piece<T>);

#[derive(Debug)]
enum Piece<T> {
    Data(T),
    Trailers(HeaderMap),
}

impl<T> Frame<T> {
    pub fn data(data: T) -> Frame<T> {
        Frame(Piece::Data(data))
    }

    pub fn trailers(trailers: HeaderMap) -> Frame<T> {
        Frame(Piece::Trailers(trailers))
    }

    pub fn is_data(&self) -> bool {
        matches!(self.0, Piece::Data(_))
    }

    pub fn is_trailers(&self) -> bool {
        matches!(self.0, Piece::Trailers(_))
    }

    pub fn data_ref(&self) -> Option<&T> {
        match &self.0 {
            Piece::Data(data) => Some(data),
            Piece::Trailers(_) => None,
        }
    }

    pub fn trailers_ref(&self) -> Option<&HeaderMap> {
        match &self.0 {
            Piece::Data(_) => None,
            Piece::Trailers(trailers) => Some(trailers),
        }
    }

    /// The data, or this frame back.
    pub fn into_data(self) -> Result<T, Frame<T>> {
        match self.0 {
            Piece::Data(data) => Ok(data),
            other => Err(Frame(other)),
        }
    }

    pub fn into_trailers(self) -> Result<HeaderMap, Frame<T>> {
        match self.0 {
            Piece::Trailers(trailers) => Ok(trailers),
            other => Err(Frame(other)),
        }
    }
}

macro_rules! forward {
    ($self:ident => $body:expr, $pinned:expr) => {
        fn poll_frame(
            $self: Pin<&mut Self>,
            cx: &mut Context<'_>,
        ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
            $pinned.poll_frame(cx)
        }

        fn is_end_stream(&$self) -> bool {
            $body.is_end_stream()
        }

        fn size_hint(&$self) -> SizeHint {
            $body.size_hint()
        }
    };
}

impl<B: Body> Body for Pin<Box<B>> {
    type Data = B::Data;
    type Error = B::Error;

    forward!(self => (**self), self.get_mut().as_mut());
}

impl<B: Body + Unpin> Body for &mut B {
    type Data = B::Data;
    type Error = B::Error;

    forward!(self => (**self), Pin::new(&mut **self.get_mut()));
}

impl<B: Body + Unpin> Body for Request<B> {
    type Data = B::Data;
    type Error = B::Error;

    forward!(self => self.body(), Pin::new(self.get_mut().body_mut()));
}

impl<B: Body + Unpin> Body for Response<B> {
    type Data = B::Data;
    type Error = B::Error;

    forward!(self => self.body(), Pin::new(self.get_mut().body_mut()));
}

/// No data.
#[derive(Debug, Default, Clone, Copy)]
pub struct Empty;

impl Empty {
    pub fn new() -> Empty {
        Empty
    }
}

impl Body for Empty {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        Poll::Ready(None)
    }

    fn is_end_stream(&self) -> bool {
        true
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(0)
    }
}

/// All data in one piece.
#[derive(Debug, Default, Clone)]
pub struct Full {
    /// None once it is taken, or if there is nothing in it.
    data: Option<Bytes>,
}

impl Full {
    pub fn new(data: Bytes) -> Full {
        Full {
            data: if data.is_empty() { None } else { Some(data) },
        }
    }
}

impl<T: Into<Bytes>> From<T> for Full {
    fn from(data: T) -> Full {
        Full::new(data.into())
    }
}

impl Body for Full {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        match self.get_mut().data.take() {
            Some(data) => Poll::Ready(Some(Ok(Frame::data(data)))),
            None => Poll::Ready(None),
        }
    }

    fn is_end_stream(&self) -> bool {
        self.data.is_none()
    }

    fn size_hint(&self) -> SizeHint {
        match &self.data {
            Some(data) => SizeHint::with_exact(data.len() as u64),
            None => SizeHint::with_exact(0),
        }
    }
}

/// Fails with `LengthLimitError` at the piece that goes over the limit.
pub struct Limited<B> {
    remaining: usize,
    inner: Pin<Box<B>>,
}

impl<B> Limited<B> {
    pub fn new(inner: B, limit: usize) -> Limited<B> {
        Limited {
            remaining: limit,
            inner: Box::pin(inner),
        }
    }
}

impl<B> Body for Limited<B>
where
    B: Body<Data = Bytes>,
    B::Error: Into<BoxError>,
{
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
        let this = self.get_mut();
        let frame = match this.inner.as_mut().poll_frame(cx) {
            Poll::Pending => return Poll::Pending,
            Poll::Ready(None) => return Poll::Ready(None),
            Poll::Ready(Some(Err(e))) => return Poll::Ready(Some(Err(e.into()))),
            Poll::Ready(Some(Ok(frame))) => frame,
        };
        let size = match frame.data_ref() {
            Some(data) => data.len(),
            None => 0,
        };
        if size > this.remaining {
            this.remaining = 0;
            return Poll::Ready(Some(Err(Box::new(LengthLimitError(())))));
        }
        this.remaining -= size;
        Poll::Ready(Some(Ok(frame)))
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        let limit = self.remaining as u64;
        let mut hint = self.inner.size_hint();
        if hint.lower() >= limit {
            hint.set_exact(limit);
        } else {
            hint.set_upper(match hint.upper() {
                Some(upper) => upper.min(limit),
                None => limit,
            });
        }
        hint
    }
}

/// See `Limited`.
#[derive(Debug)]
pub struct LengthLimitError(());

impl fmt::Display for LengthLimitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("length limit exceeded")
    }
}

impl std::error::Error for LengthLimitError {}

/// What can be done with any body.
pub trait BodyExt: Body {
    /// The next piece, or None at the end.
    fn frame(&mut self) -> NextFrame<'_, Self> {
        NextFrame { body: self }
    }

    /// Everything, or the first error.
    fn collect(self) -> Collect<Self>
    where
        Self: Sized,
    {
        Collect {
            body: Box::pin(self),
            collected: Some(Collected::default()),
        }
    }
}

impl<B: Body> BodyExt for B {}

/// See `BodyExt::frame`.
#[must_use = "futures do nothing unless you `.await` or poll them"]
pub struct NextFrame<'a, B: ?Sized> {
    body: &'a mut B,
}

impl<B: Body + Unpin> Future for NextFrame<'_, B> {
    type Output = Option<Result<Frame<B::Data>, B::Error>>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut *self.get_mut().body).poll_frame(cx)
    }
}

/// See `BodyExt::collect`.
#[must_use = "futures do nothing unless you `.await` or poll them"]
pub struct Collect<B> {
    body: Pin<Box<B>>,
    collected: Option<Collected>,
}

impl<B: Body<Data = Bytes>> Future for Collect<B> {
    type Output = Result<Collected, B::Error>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        loop {
            match this.body.as_mut().poll_frame(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Some(Err(e))) => return Poll::Ready(Err(e)),
                Poll::Ready(Some(Ok(frame))) => {
                    if let Some(collected) = &mut this.collected {
                        collected.push(frame);
                    }
                }
                Poll::Ready(None) => {
                    return Poll::Ready(Ok(this.collected.take().expect("polled after complete")));
                }
            }
        }
    }
}

/// All pieces of a body.
#[derive(Debug, Default)]
pub struct Collected {
    pieces: Vec<Bytes>,
    trailers: Option<HeaderMap>,
}

impl Collected {
    fn push(&mut self, frame: Frame<Bytes>) {
        match frame.0 {
            Piece::Data(data) => {
                if !data.is_empty() {
                    self.pieces.push(data);
                }
            }
            Piece::Trailers(trailers) => match &mut self.trailers {
                Some(all) => all.extend(trailers),
                None => self.trailers = Some(trailers),
            },
        }
    }

    pub fn trailers(&self) -> Option<&HeaderMap> {
        self.trailers.as_ref()
    }

    /// The data in one piece, without a copy if it was one.
    pub fn to_bytes(mut self) -> Bytes {
        if self.pieces.len() < 2 {
            return self.pieces.pop().unwrap_or_default();
        }
        let size: usize = self.pieces.iter().map(|piece| piece.len()).sum();
        let mut all: Vec<u8> = Vec::with_capacity(size);
        for piece in &self.pieces {
            all.extend_from_slice(piece.as_slice());
        }
        Bytes::from(all)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::task::{Wake, Waker};

    use super::*;
    use crate::HeaderValue;

    struct Idle;

    impl Wake for Idle {
        fn wake(self: Arc<Self>) {}
    }

    /// For futures that never wait.
    fn now<F: Future>(future: F) -> F::Output {
        let waker = Waker::from(Arc::new(Idle));
        let mut future = Box::pin(future);
        match future.as_mut().poll(&mut Context::from_waker(&waker)) {
            Poll::Ready(out) => out,
            Poll::Pending => panic!("the future waits"),
        }
    }

    struct Pieces(Vec<Frame<Bytes>>);

    impl Body for Pieces {
        type Data = Bytes;
        type Error = Infallible;

        fn poll_frame(
            self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
        ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
            Poll::Ready(self.get_mut().0.pop().map(Ok))
        }
    }

    fn pieces() -> Pieces {
        let mut trailers = HeaderMap::new();
        trailers.insert("a", HeaderValue::from_static("b"));
        Pieces(vec![
            Frame::trailers(trailers),
            Frame::data(Bytes::from("cd")),
            Frame::data(Bytes::new()),
            Frame::data(Bytes::from("ab")),
        ])
    }

    #[test]
    fn collects_data_and_trailers() {
        let all = now(pieces().collect()).unwrap();
        assert_eq!(all.trailers().unwrap()["a"], "b");
        assert_eq!(all.to_bytes(), "abcd");
        assert_eq!(now(Full::from("x").collect()).unwrap().to_bytes(), "x");
        assert_eq!(now(Empty::new().collect()).unwrap().to_bytes().len(), 0);
        let mut body = Full::from(vec![1u8]);
        assert!(now(body.frame()).unwrap().unwrap().is_data());
        assert!(body.is_end_stream() && now(body.frame()).is_none());
    }

    #[test]
    fn limits() {
        assert_eq!(
            now(Limited::new(pieces(), 4).collect()).unwrap().to_bytes(),
            "abcd"
        );
        let why = now(Limited::new(pieces(), 3).collect()).unwrap_err();
        assert!(why.downcast_ref::<LengthLimitError>().is_some());
        let hint = Limited::new(Full::from("abc"), 2).size_hint();
        assert_eq!(hint.exact(), Some(2));
        assert_eq!(Limited::new(pieces(), 2).size_hint().upper(), Some(2));
    }
}

//! The codec decoder on one long-lived thread that owns it from load (#595).
//!
//! LiteRT's GPU delegate must run on the thread that created it, and its GL path binds a context to that thread. So
//! the decoder is built on its own thread at load, and every call into it (a batch decode, a frame stream's push and
//! finish) is made there for the engine's whole life. The engine's side holds only channels, so it may be used from
//! any thread: the caller's for a sequential render, the overlapped scheduler's worker for an overlapped one. Either
//! way the runtime underneath sees one thread. Dropping the engine closes the channel, and the thread drops the
//! decoder on the thread that made it, then ends.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread::JoinHandle;

use ggtts_core::engine::{EngineError, Pcm};

use crate::codec::{CarriedState, CodecDecoder, Config};
use crate::stream::{Context, FrameDecoder};

enum Req {
    Decode(Vec<i32>),
    /// Open a frame stream: `None` is [`CodecDecoder::stream`], `Some` is [`CodecDecoder::stream_in`].
    Open {
        every: usize,
        hold: usize,
        context: Option<Context>,
    },
    Push(Vec<i32>),
    Finish,
    /// A stream dropped before its finish: end it without decoding the rest.
    Close,
    /// [`CodecDecoder::carried_block_frames`].
    CarriedFrames,
    /// [`CodecDecoder::carried_block`]: the state goes to the thread and comes back with the samples.
    CarriedBlock {
        state: CarriedState,
        codes: Vec<i32>,
        pos: usize,
    },
}

enum Resp {
    Pcm(Result<Pcm, EngineError>),
    Opened(Result<(), EngineError>),
    Pushed(Result<Option<Vec<f32>>, EngineError>),
    Finished(Result<Vec<f32>, EngineError>),
    CarriedFrames(Option<usize>),
    Block(CarriedState, Result<Vec<f32>, EngineError>),
}

/// A [`CodecDecoder`] that runs on its own thread ([module docs](self)).
pub struct DecoderThread {
    tx: Option<Sender<Req>>,
    rx: Receiver<Resp>,
    handle: Option<JoinHandle<()>>,
    config: Config,
}

fn lost() -> EngineError {
    EngineError("the codec decoder thread stopped".into())
}

fn protocol() -> EngineError {
    EngineError("the codec decoder thread answered out of turn".into())
}

impl DecoderThread {
    /// Start the thread and build the decoder on it with `make`, which also returns a value for the caller (the
    /// runtime that loaded, say). A `make` that fails ends the thread and returns its error here.
    pub fn spawn<T, F>(make: F) -> Result<(Self, T), EngineError>
    where
        T: Send + 'static,
        F: FnOnce() -> Result<(Box<dyn CodecDecoder>, T), EngineError> + Send + 'static,
    {
        let (tx, reqs) = channel::<Req>();
        let (resps, rx) = channel::<Resp>();
        let (ready_tx, ready) = channel::<Result<(Config, T), EngineError>>();
        let handle = std::thread::Builder::new()
            .name("ggtts-codec".into())
            .spawn(move || {
                let mut decoder = match make() {
                    Ok((d, t)) => {
                        if ready_tx.send(Ok((d.config().clone(), t))).is_err() {
                            return;
                        }
                        d
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                serve(&mut *decoder, &reqs, &resps);
            })
            .map_err(|e| EngineError(format!("could not start the codec decoder thread: {e}")))?;
        let (config, t) = match ready.recv() {
            Ok(r) => r?,
            Err(_) => {
                let _ = handle.join();
                return Err(lost());
            }
        };
        Ok((
            Self {
                tx: Some(tx),
                rx,
                handle: Some(handle),
                config,
            },
            t,
        ))
    }

    fn call(&self, req: Req) -> Result<Resp, EngineError> {
        self.tx.as_ref().ok_or_else(lost)?.send(req).map_err(|_| lost())?;
        self.rx.recv().map_err(|_| lost())
    }

    fn open(&mut self, every: usize, hold: usize, context: Option<Context>) -> Result<(), EngineError> {
        match self.call(Req::Open { every, hold, context })? {
            Resp::Opened(r) => r,
            _ => Err(protocol()),
        }
    }

    /// A frame stream with carried state ([`Context::Carried`]), or with the exact prefix ([`Context::Prefix`])
    /// where the decoder refuses carried state, as the LiteRT decoder does (#863): a refused open leaves the thread
    /// idle, so the second open is clean. The context that opened comes back with the stream.
    pub fn stream_carried_or_prefix(
        &mut self,
        every: usize,
        hold: usize,
    ) -> Result<(Box<dyn FrameDecoder + '_>, Context), EngineError> {
        let context = match self.open(every, hold, Some(Context::Carried)) {
            Ok(()) => Context::Carried,
            Err(_) => {
                self.open(every, hold, Some(Context::Prefix))?;
                Context::Prefix
            }
        };
        let stream: Box<dyn FrameDecoder + '_> = Box::new(ThreadStream {
            owner: self,
            frames: 0,
            open: true,
        });
        Ok((stream, context))
    }
}

/// The decoder thread's loop: one request at a time, a frame stream served until its finish or close.
fn serve(decoder: &mut dyn CodecDecoder, reqs: &Receiver<Req>, resps: &Sender<Resp>) {
    while let Ok(req) = reqs.recv() {
        let answer = match req {
            Req::Decode(codes) => Resp::Pcm(decoder.decode(&codes)),
            Req::CarriedFrames => Resp::CarriedFrames(decoder.carried_block_frames()),
            Req::CarriedBlock { mut state, codes, pos } => {
                let r = decoder.carried_block(&mut state, &codes, pos);
                Resp::Block(state, r)
            }
            Req::Open { every, hold, context } => {
                let stream = match context {
                    None => Ok(decoder.stream(every, hold)),
                    Some(c) => decoder.stream_in(every, hold, c),
                };
                match stream {
                    Err(e) => Resp::Opened(Err(e)),
                    Ok(mut stream) => {
                        if resps.send(Resp::Opened(Ok(()))).is_err() {
                            return;
                        }
                        loop {
                            match reqs.recv() {
                                Ok(Req::Push(frame)) => {
                                    if resps.send(Resp::Pushed(stream.push(&frame))).is_err() {
                                        return;
                                    }
                                }
                                Ok(Req::Finish) => {
                                    if resps.send(Resp::Finished(stream.finish())).is_err() {
                                        return;
                                    }
                                    break;
                                }
                                Ok(Req::Close) => break,
                                // A stream borrows its owner mutably, so nothing else is asked while it is open.
                                Ok(_) => break,
                                Err(_) => return,
                            }
                        }
                        continue;
                    }
                }
            }
            // No stream is open: a late close has nothing to end.
            Req::Push(_) | Req::Finish | Req::Close => continue,
        };
        if resps.send(answer).is_err() {
            return;
        }
    }
}

impl Drop for DecoderThread {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl CodecDecoder for DecoderThread {
    fn config(&self) -> &Config {
        &self.config
    }

    fn decode(&mut self, codes: &[i32]) -> Result<Pcm, EngineError> {
        match self.call(Req::Decode(codes.to_vec()))? {
            Resp::Pcm(r) => r,
            _ => Err(protocol()),
        }
    }

    fn stream(&mut self, every: usize, hold: usize) -> Box<dyn FrameDecoder + '_> {
        match self.open(every, hold, None) {
            Ok(()) => Box::new(ThreadStream {
                owner: self,
                frames: 0,
                open: true,
            }),
            Err(e) => Box::new(FailedStream(Some(e))),
        }
    }

    fn stream_in(
        &mut self,
        every: usize,
        hold: usize,
        context: Context,
    ) -> Result<Box<dyn FrameDecoder + '_>, EngineError> {
        self.open(every, hold, Some(context))?;
        Ok(Box::new(ThreadStream {
            owner: self,
            frames: 0,
            open: true,
        }))
    }

    fn carried_block_frames(&mut self) -> Option<usize> {
        match self.call(Req::CarriedFrames) {
            Ok(Resp::CarriedFrames(n)) => n,
            _ => None,
        }
    }

    fn carried_block(&mut self, state: &mut CarriedState, codes: &[i32], pos: usize) -> Result<Vec<f32>, EngineError> {
        let req = Req::CarriedBlock {
            state: std::mem::take(state),
            codes: codes.to_vec(),
            pos,
        };
        match self.call(req)? {
            Resp::Block(back, r) => {
                *state = back;
                r
            }
            _ => Err(protocol()),
        }
    }
}

/// A frame stream on the decoder thread: each push and the finish are answered there.
struct ThreadStream<'a> {
    owner: &'a mut DecoderThread,
    frames: usize,
    open: bool,
}

impl FrameDecoder for ThreadStream<'_> {
    fn push(&mut self, frame: &[i32]) -> Result<Option<Vec<f32>>, EngineError> {
        if !self.open {
            return Err(EngineError("the frame stream is finished".into()));
        }
        self.frames += 1;
        match self.owner.call(Req::Push(frame.to_vec()))? {
            Resp::Pushed(r) => r,
            _ => Err(protocol()),
        }
    }

    fn finish(&mut self) -> Result<Vec<f32>, EngineError> {
        if !self.open {
            return Err(EngineError("the frame stream is finished".into()));
        }
        self.open = false;
        match self.owner.call(Req::Finish)? {
            Resp::Finished(r) => r,
            _ => Err(protocol()),
        }
    }

    fn frames(&self) -> usize {
        self.frames
    }
}

impl Drop for ThreadStream<'_> {
    fn drop(&mut self) {
        if self.open {
            if let Some(tx) = &self.owner.tx {
                let _ = tx.send(Req::Close);
            }
        }
    }
}

/// A stream whose open failed (the decoder thread had stopped): every call returns that error.
struct FailedStream(Option<EngineError>);

impl FrameDecoder for FailedStream {
    fn push(&mut self, _frame: &[i32]) -> Result<Option<Vec<f32>>, EngineError> {
        Err(self.0.take().unwrap_or_else(lost))
    }

    fn finish(&mut self) -> Result<Vec<f32>, EngineError> {
        Err(self.0.take().unwrap_or_else(lost))
    }

    fn frames(&self) -> usize {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use std::thread::ThreadId;

    /// Each call into a [`Recorder`], by name, with the thread it ran on.
    type Seen = Arc<Mutex<Vec<(&'static str, ThreadId)>>>;

    /// A decoder that records the thread of every call into it, including its creation and its drop.
    struct Recorder {
        config: Config,
        seen: Seen,
    }

    impl Recorder {
        fn note(&self, what: &'static str) {
            self.seen.lock().unwrap().push((what, std::thread::current().id()));
        }
    }

    impl Drop for Recorder {
        fn drop(&mut self) {
            self.note("drop");
        }
    }

    struct RecStream<'a>(&'a Recorder, usize);

    impl FrameDecoder for RecStream<'_> {
        fn push(&mut self, frame: &[i32]) -> Result<Option<Vec<f32>>, EngineError> {
            self.0.note("push");
            self.1 += 1;
            Ok(Some(vec![frame[0] as f32]))
        }
        fn finish(&mut self) -> Result<Vec<f32>, EngineError> {
            self.0.note("finish");
            Ok(vec![-1.0])
        }
        fn frames(&self) -> usize {
            self.1
        }
    }

    impl CodecDecoder for Recorder {
        fn config(&self) -> &Config {
            &self.config
        }
        fn decode(&mut self, codes: &[i32]) -> Result<Pcm, EngineError> {
            self.note("decode");
            if codes.first() == Some(&-1) {
                return Err(EngineError("planted decode failure".into()));
            }
            Ok(Pcm {
                samples: codes.iter().map(|&c| c as f32).collect(),
                sample_rate: 24000,
            })
        }
        fn stream(&mut self, _every: usize, _hold: usize) -> Box<dyn FrameDecoder + '_> {
            self.note("open");
            Box::new(RecStream(self, 0))
        }
        fn stream_in(
            &mut self,
            _every: usize,
            _hold: usize,
            context: Context,
        ) -> Result<Box<dyn FrameDecoder + '_>, EngineError> {
            if context != Context::Prefix {
                return Err(EngineError("planted: no carried state".into()));
            }
            self.note("open");
            Ok(Box::new(RecStream(self, 0)))
        }
    }

    fn spawn_recorder() -> (DecoderThread, Seen) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s = seen.clone();
        let (t, ()) = DecoderThread::spawn(move || {
            let r = Recorder {
                config: Config::of_defaults(),
                seen: s,
            };
            r.note("create");
            Ok((Box::new(r) as Box<dyn CodecDecoder>, ()))
        })
        .unwrap();
        (t, seen)
    }

    /// Every call into the decoder, from its creation to its drop, runs on one thread that is not the caller's, even
    /// when the calls come from several threads in turn (a sequential render, then an overlapped one's worker).
    #[test]
    fn every_call_runs_on_the_thread_that_created_the_decoder() {
        let (mut t, seen) = spawn_recorder();
        assert_eq!(t.decode(&[1, 2]).unwrap().samples, vec![1.0, 2.0]);
        std::thread::scope(|s| {
            s.spawn(|| assert_eq!(t.decode(&[3]).unwrap().samples, vec![3.0]));
        });
        {
            let mut st = t.stream(4, 2);
            assert_eq!(st.push(&[7]).unwrap(), Some(vec![7.0]));
            assert_eq!(st.frames(), 1);
            assert_eq!(st.finish().unwrap(), vec![-1.0]);
        }
        // A stream dropped before its finish is closed, and the decoder answers the next call.
        {
            let mut st = t.stream_in(4, 2, Context::Prefix).unwrap();
            st.push(&[8]).unwrap();
        }
        assert_eq!(t.decode(&[9]).unwrap().samples, vec![9.0]);
        drop(t);
        let seen = seen.lock().unwrap();
        let owner = seen[0].1;
        assert_ne!(owner, std::thread::current().id());
        assert!(seen.iter().all(|(_, id)| *id == owner), "{seen:?}");
        let kinds: Vec<_> = seen.iter().map(|(k, _)| *k).collect();
        assert_eq!(
            kinds,
            ["create", "decode", "decode", "open", "push", "finish", "open", "push", "decode", "drop"]
        );
    }

    /// The decoder's errors come back as they are; a failed open comes back from `stream_in`, and the decoder still
    /// answers after both.
    #[test]
    fn errors_come_back_and_the_thread_carries_on() {
        let (mut t, _seen) = spawn_recorder();
        assert_eq!(t.decode(&[-1]).unwrap_err().0, "planted decode failure");
        assert_eq!(
            t.stream_in(4, 2, Context::Carried).err().unwrap().0,
            "planted: no carried state"
        );
        assert_eq!(t.decode(&[5]).unwrap().samples, vec![5.0]);
    }

    /// A decoder that refuses carried state streams by the exact prefix instead, and says so; the thread answers after.
    #[test]
    fn a_decoder_without_carried_state_streams_by_prefix() {
        let (mut t, seen) = spawn_recorder();
        {
            let (mut st, context) = t.stream_carried_or_prefix(4, 2).unwrap();
            assert_eq!(context, Context::Prefix);
            assert_eq!(st.push(&[7]).unwrap(), Some(vec![7.0]));
            assert_eq!(st.finish().unwrap(), vec![-1.0]);
        }
        assert_eq!(t.decode(&[9]).unwrap().samples, vec![9.0]);
        drop(t);
        let kinds: Vec<_> = seen.lock().unwrap().iter().map(|(k, _)| *k).collect();
        assert_eq!(kinds, ["create", "open", "push", "finish", "decode", "drop"]);
    }

    /// A load that fails on the decoder thread returns its error from `spawn`, and the thread ends.
    #[test]
    fn a_failed_load_is_returned_from_spawn() {
        let r = DecoderThread::spawn::<(), _>(|| Err(EngineError("planted load failure".into())));
        assert_eq!(r.err().unwrap().0, "planted load failure");
    }

    /// The decoder side holds only channels, so it may move to another thread (the overlapped scheduler's worker)
    /// without an `unsafe impl Send`.
    #[test]
    fn the_handle_is_send() {
        fn send<T: Send>() {}
        send::<DecoderThread>();
    }
}

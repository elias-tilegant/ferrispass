//! Windows open one after the other. GPUI makes a window a few turns after it
//! was asked for. Whoever asks next waits for it here and finds it.
//!
//! The only thing work in here may `await` is a window it opens. That always
//! ends, with the window or an error. Anything else would hold up every window
//! after it, a dialog for as long as nobody answers.

use std::pin::Pin;

use async_channel::Sender;
use gpui::{App, AsyncApp, Global};

type Work = Box<dyn FnOnce(AsyncApp) -> Pin<Box<dyn Future<Output = ()>>>>;

struct Turns(Sender<Work>);

impl Global for Turns {}

/// Runs `work` once everything that was asked for before is done. Never at
/// once, so it can be asked for from inside a window.
pub(crate) fn in_turn(cx: &mut App, work: impl AsyncFnOnce(&mut AsyncApp) + 'static) {
    if !cx.has_global::<Turns>() {
        let (sender, asked) = async_channel::unbounded::<Work>();
        cx.set_global(Turns(sender));
        cx.spawn(async move |cx| {
            while let Ok(work) = asked.recv().await {
                work(cx.clone()).await;
            }
        })
        .detach();
    }
    let work: Work = Box::new(|mut cx| Box::pin(async move { work(&mut cx).await }));
    let _ = cx.global::<Turns>().0.try_send(work);
}

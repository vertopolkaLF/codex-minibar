//! Experimental WARP startup. Never rebuild an open window to change devices.
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

use futures::{StreamExt, channel::mpsc};
use gpui::{AppContext, AsyncApp, WindowHandle};
use gpui_renderer_d3d11::{GpuWarmup, Handoff, PreparedGpu};

use super::{PopupRoot, toast};
use crate::platform::logger::info;

const KEEP_READY: Duration = Duration::from_secs(2);

thread_local! {
    static WAKE: RefCell<Option<mpsc::Sender<()>>> = const { RefCell::new(None) };
}

/// The popup was parked, an auxiliary window closed, or the toast host went
/// idle. Coalesce events; eligibility is always rechecked on the UI thread.
pub(super) fn wake() {
    let _ = WAKE.try_with(|slot| {
        if let Some(sender) = slot.borrow_mut().as_mut() {
            let _ = sender.try_send(());
        }
    });
}

#[derive(Debug, PartialEq)]
enum Step {
    Stop,
    Sleep,
    Prepare,
    Retry,
    Release,
    Install,
}

fn next_step(cancelled: bool, parked: bool, alone: bool, ready: Option<Duration>) -> Step {
    match (cancelled, parked && alone, ready) {
        (true, _, _) => Step::Stop,
        (_, true, Some(_)) => Step::Install,
        (_, true, None) => Step::Prepare,
        (_, false, None) => Step::Sleep,
        (_, false, Some(age)) if age >= KEEP_READY => Step::Release,
        _ => Step::Retry,
    }
}

async fn prepare(cx: &AsyncApp) -> Option<Box<PreparedGpu>> {
    cx.background_spawn(async {
        let started = Instant::now();
        match std::panic::catch_unwind(PreparedGpu::prepare)
            .unwrap_or_else(|_| Err(anyhow::anyhow!("D3D11 worker panicked")))
        {
            Ok(gpu) => {
                info(format!(
                    "warp-start GPU prepared in {:?}",
                    started.elapsed()
                ));
                Some(Box::new(gpu))
            }
            Err(error) => {
                info(format!("warp-start staying on WARP: {error:#}"));
                None
            }
        }
    })
    .await
}

pub(super) async fn run(popup: WindowHandle<PopupRoot>, startup: GpuWarmup, cx: &mut AsyncApp) {
    let Some(gpu) = prepare(cx).await else { return };
    let mut ready = Some((gpu, Instant::now()));
    let (sender, mut events) = mpsc::channel(1);
    WAKE.set(Some(sender));
    loop {
        let hidden = popup.read_with(cx, |root, _| !root.host.visible());
        let cancelled = hidden.is_err() || startup.cancelled();
        let parked = !cancelled && hidden.unwrap_or(false) && startup.parked();
        if parked && !startup.popup_only() {
            toast::retire_idle_host(cx);
        }
        match next_step(
            cancelled,
            parked,
            startup.popup_only(),
            ready.as_ref().map(|(_, t)| t.elapsed()),
        ) {
            Step::Stop => break,
            Step::Sleep => {
                // A pinned popup or Settings can stay open for hours. Retain
                // neither a second device nor a periodic wakeup while blocked.
                if events.next().await.is_none() {
                    break;
                }
            }
            Step::Prepare => {
                let Some(gpu) = prepare(cx).await else { break };
                ready = Some((gpu, Instant::now()));
            }
            Step::Retry => {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await
            }
            Step::Release => {
                let unused = ready.take();
                cx.background_spawn(async move {
                    drop(unused);
                    info("warp-start released idle GPU; waiting for hidden popup");
                })
                .await;
            }
            Step::Install => {
                let Some((gpu, since)) = ready.take() else {
                    break;
                };
                let install = Instant::now();
                match startup.try_install(gpu) {
                    Ok(Handoff::Busy(gpu)) => {
                        // A monitor check or settings write won this turn.
                        ready = Some((gpu, since));
                        cx.background_executor()
                            .timer(Duration::from_millis(16))
                            .await;
                        continue;
                    }
                    Ok(Handoff::Installed(warp)) => {
                        let _ = popup.update(cx, |_, window, _| window.refresh());
                        let elapsed = install.elapsed();
                        cx.background_spawn(async move {
                            info(format!("warp-start GPU installed in {elapsed:?}"));
                            warp.release();
                            info("warp-start WARP released");
                        })
                        .detach();
                    }
                    Err(error) => {
                        cx.background_spawn(async move {
                            info(format!("warp-start handoff skipped: {error:#}"));
                        })
                        .detach();
                    }
                }
                break;
            }
        }
    }
    WAKE.take();
    if let Some(unused) = ready {
        cx.background_spawn(async move { drop(unused) }).detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warp_start_renderer_drop_before_sleep_is_not_lost() {
        let (sender, mut events) = mpsc::channel(1);
        WAKE.set(Some(sender));
        // GPUI can drop the auxiliary renderer while the unused GPU is
        // still being released on a worker, before we await the event.
        wake();
        assert!(events.try_recv().is_ok());
        assert!(events.try_recv().is_err());
        WAKE.take();
        wake();
        assert!(events.try_recv().is_err());
    }

    #[test]
    fn warp_start_visible_popup_or_auxiliary_window_bounds_gpu_lifetime() {
        for (parked, alone) in [(false, false), (false, true), (true, false)] {
            assert_eq!(
                next_step(false, parked, alone, Some(Duration::ZERO)),
                Step::Retry
            );
            assert_eq!(
                next_step(false, parked, alone, Some(KEEP_READY)),
                Step::Release
            );
            assert_eq!(next_step(false, parked, alone, None), Step::Sleep);
        }
        assert_eq!(next_step(false, true, true, None), Step::Prepare);
        assert_eq!(
            next_step(false, true, true, Some(KEEP_READY)),
            Step::Install
        );
    }

    #[test]
    fn warp_start_manual_switch_or_recovery_cancels_even_a_ready_gpu() {
        for ready in [None, Some(Duration::ZERO), Some(KEEP_READY)] {
            for parked in [false, true] {
                assert_eq!(next_step(true, parked, true, ready), Step::Stop);
            }
        }
    }
}

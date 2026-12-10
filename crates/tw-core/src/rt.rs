//! The tokio runtime behind transports and sessions.
//!
//! By default the core creates and owns a multi-thread runtime on first use.
//! A host that already has one can hand over its handle with [`set_handle`]
//! before the first session is opened.

use std::future::Future;
use std::sync::OnceLock;

use tokio::runtime::{Handle, Runtime};
use tokio::task::JoinHandle;

static HANDLE: OnceLock<Handle> = OnceLock::new();
static OWNED: OnceLock<Runtime> = OnceLock::new();

/// Use the host's runtime instead of creating one. Returns false if a runtime is already chosen.
pub fn set_handle(handle: Handle) -> bool {
    HANDLE.set(handle).is_ok()
}

/// The runtime handle in use (created on first call when the host gave none).
pub fn handle() -> Handle {
    HANDLE
        .get_or_init(|| {
            let rt = OWNED.get_or_init(|| {
                tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .thread_name("tw-core")
                    .build()
                    .expect("cannot start the tokio runtime")
            });
            rt.handle().clone()
        })
        .clone()
}

pub fn spawn<F>(future: F) -> JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    handle().spawn(future)
}

pub fn spawn_blocking<F, T>(f: F) -> JoinHandle<T>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    handle().spawn_blocking(f)
}

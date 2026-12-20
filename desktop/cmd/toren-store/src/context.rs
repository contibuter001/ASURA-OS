use crate::helpers::Context;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::sync::Once;

/// Transaction cancellation is driven by SIGTERM/SIGINT, which is how the
/// window cancels, while SIGPIPE and SIGHUP are ignored so a closed pipe or
/// hangup never kills a package transaction halfway.
static TRANSACTION_CANCELLED: AtomicBool = AtomicBool::new(false);
static SIGNALS_INSTALLED: Once = Once::new();

extern "C" fn handle_transaction_signal(_signal: libc::c_int) {
    TRANSACTION_CANCELLED.store(true, Ordering::SeqCst);
}

fn install_transaction_signals() {
    SIGNALS_INSTALLED.call_once(|| unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
        libc::signal(libc::SIGHUP, libc::SIG_IGN);
        libc::signal(
            libc::SIGTERM,
            handle_transaction_signal as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGINT,
            handle_transaction_signal as *const () as libc::sighandler_t,
        );
    });
}

pub struct TransactionContext {
    _private: (),
}

impl TransactionContext {
    pub fn stop(self) {
        // Signals stay ignored for the process, like Go's signal.Ignore; only
        // the cancellation flag is reset when the transaction ends.
    }
}

impl Drop for TransactionContext {
    fn drop(&mut self) {
        TRANSACTION_CANCELLED.store(false, Ordering::SeqCst);
    }
}

/// transaction_context returns a context that ends on SIGTERM or SIGINT and
/// ignores SIGPIPE and SIGHUP for the rest of the process.
pub fn transaction_context() -> (Context, TransactionContext) {
    install_transaction_signals();
    TRANSACTION_CANCELLED.store(false, Ordering::SeqCst);
    (
        Context::from_static(&TRANSACTION_CANCELLED),
        TransactionContext { _private: () },
    )
}

/// A cancelled-by-flag helper for callers that need their own context.
pub fn cancellable_context() -> (Context, Arc<AtomicBool>) {
    let flag = Arc::new(AtomicBool::new(false));
    (Context::from_arc(flag.clone(), None), flag)
}

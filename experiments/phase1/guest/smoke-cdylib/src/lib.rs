use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::cell::Cell;

static CONSTRUCTOR_RAN: AtomicBool = AtomicBool::new(false);
static INIT_VALUE: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static TLS_COUNTER: Cell<u32> = const { Cell::new(0) };
}

extern "C" fn smoke_ctor() {
    INIT_VALUE.store(0x5a17_0001, Ordering::SeqCst);
    CONSTRUCTOR_RAN.store(true, Ordering::SeqCst);
}

#[used]
#[link_section = ".init_array"]
static SMOKE_INIT_ARRAY: extern "C" fn() = smoke_ctor;

#[no_mangle]
pub extern "C" fn smoke_value(x: u32) -> u32 {
    x.wrapping_mul(3).wrapping_add(7)
}

#[no_mangle]
pub extern "C" fn smoke_constructor_ran() -> i32 {
    if CONSTRUCTOR_RAN.load(Ordering::SeqCst) { 1 } else { 0 }
}

#[no_mangle]
pub extern "C" fn smoke_init_value() -> u32 {
    INIT_VALUE.load(Ordering::SeqCst)
}

#[no_mangle]
pub extern "C" fn smoke_tls_inc() -> u32 {
    TLS_COUNTER.with(|c| {
        let n = c.get() + 1;
        c.set(n);
        n
    })
}

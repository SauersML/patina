//! What one drum board costs to build: time and heap. Builds on both sides.
use patina::drums::DrumMachine;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, AtomicUsize, Ordering::Relaxed};

struct Counted;
static BYTES: AtomicIsize = AtomicIsize::new(0);
static CALLS: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        BYTES.fetch_add(layout.size() as isize, Relaxed);
        CALLS.fetch_add(1, Relaxed);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        BYTES.fetch_sub(layout.size() as isize, Relaxed);
        System.dealloc(ptr, layout)
    }
}

#[global_allocator]
static HEAP: Counted = Counted;

fn main() {
    for rate in [48_000.0f32, 96_000.0] {
        let (bytes, calls) = (BYTES.load(Relaxed), CALLS.load(Relaxed));
        let board = DrumMachine::new(rate);
        let (heap, calls) = (BYTES.load(Relaxed) - bytes, CALLS.load(Relaxed) - calls);
        drop(std::hint::black_box(board));
        let mut times: Vec<f64> = (0..401)
            .map(|_| {
                let start = std::time::Instant::now();
                std::hint::black_box(DrumMachine::new(rate));
                start.elapsed().as_secs_f64() * 1e6
            })
            .collect();
        times.sort_by(f64::total_cmp);
        println!(
            "DrumMachine::new at {rate} Hz: {:.1} us (median of 401, fastest {:.1}), {} bytes itself, {heap} on the heap in {calls} allocations",
            times[200],
            times[0],
            std::mem::size_of::<DrumMachine>()
        );
    }
}

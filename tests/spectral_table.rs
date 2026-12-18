//! A spectral effect switched on while playing finds the transform's table
//! built, so the audio callback does not wait on the heap.
//!
//! Alone in this file, and so in its process: whoever transforms first builds
//! the table, and another test (a piano, say) would hide that it was missing.
use patina::{song::Param, voice_manager::VoiceManager};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    hint::black_box,
};

struct CountedAllocator;

// Per thread: the test harness allocates on its own
thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

// (growing a block goes through `alloc` as well)
unsafe impl GlobalAlloc for CountedAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.set(ALLOCATIONS.get() + 1);
        System.alloc(layout)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout);
    }
}

#[global_allocator]
static ALLOCATOR: CountedAllocator = CountedAllocator;

#[test]
fn a_spectral_effect_switched_on_while_playing_never_allocates() {
    let mut vm = VoiceManager::new(48_000.0, 10);
    vm.arm_spectral(0); // as the song player does before the first sample
    let before = ALLOCATIONS.get();
    vm.note_on(48, 0.8);
    for frame in 0..24_000 {
        if frame == 12_000 {
            vm.set_spectral(0, Param::SpecBlur, 0.6);
        }
        black_box(vm.render_next());
    }
    assert_eq!(ALLOCATIONS.get() - before, 0, "live playback allocated");
}

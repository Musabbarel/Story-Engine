//! Bump arenas with a fixed capacity. They never grow.
//!
//! * `FrameArena`: scratch memory for one frame. `reset` takes `&mut self`, so the borrow checker
//!   rejects any reset while a reference from `alloc` is still alive.
//! * `ZoneArena`: memory for a level or zone, freed as a whole with `free_all` (also `&mut self`) or drop.
//! * Types that need `Drop` are rejected at compile time (the arena never runs destructors).
//! * Exhaustion returns `ArenaFull`; convert it with `AngineError::from` for the fixed error format (E0200).
//!
//! ```compile_fail
//! use angine_engine::core::arena::FrameArena;
//! let arena = FrameArena::new(1024);
//! let _ = arena.alloc(String::new()); // String needs Drop: compile error
//! ```
//!
//! ```compile_fail
//! use angine_engine::core::arena::FrameArena;
//! let mut arena = FrameArena::new(1024);
//! let x = arena.alloc(5u32).unwrap();
//! arena.reset(); // x is still borrowed: compile error
//! *x += 1;
//! ```

// Bump allocation hands out `&mut` from `&self` by design; each call gets bytes no other reference sees.
#![allow(clippy::mut_from_ref)]

use std::cell::{Cell, UnsafeCell};
use std::mem::{MaybeUninit, align_of, needs_drop, size_of};

use super::error::{self, AngineError};

/// Allocation did not fit. Cheap to build (no heap), so it is safe on the hot path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArenaFull {
    pub requested: usize,
    pub align: usize,
    pub used: usize,
    pub capacity: usize,
}

impl From<ArenaFull> for AngineError {
    fn from(f: ArenaFull) -> Self {
        AngineError::new(
            error::ARENA_EXHAUSTED,
            format!("{} bytes (align {})", f.requested, f.align),
            format!("used {} + request {}", f.used, f.requested),
            format!("capacity {}", f.capacity),
        )
    }
}

struct Bump {
    buf: Box<[UnsafeCell<MaybeUninit<u8>>]>,
    used: Cell<usize>,
    high_water: usize,
}

impl Bump {
    fn new(capacity: usize) -> Self {
        let buf = (0..capacity).map(|_| UnsafeCell::new(MaybeUninit::uninit())).collect();
        Self { buf, used: Cell::new(0), high_water: 0 }
    }

    fn alloc_raw(&self, size: usize, align: usize) -> Result<*mut u8, ArenaFull> {
        let full = |used| ArenaFull { requested: size, align, used, capacity: self.buf.len() };
        let used = self.used.get();
        let base = self.buf.as_ptr() as usize;
        // Align the real address, not the offset: the buffer base may be less aligned than `align`.
        let start = (base + used).checked_next_multiple_of(align).ok_or(full(used))? - base;
        let end = start.checked_add(size).filter(|&e| e <= self.buf.len()).ok_or(full(used))?;
        self.used.set(end);
        // SAFETY: start <= end <= len, so the pointer stays inside the buffer (or one past it for size 0).
        Ok(unsafe { UnsafeCell::raw_get(self.buf.as_ptr().add(start)).cast::<u8>() })
    }

    fn alloc<T>(&self, value: T) -> Result<&mut T, ArenaFull> {
        const { assert!(!needs_drop::<T>(), "arena types must not need Drop") };
        let p = self.alloc_raw(size_of::<T>(), align_of::<T>())?.cast::<T>();
        // SAFETY: p is aligned for T, in bounds, and exclusive: the bump cursor never hands out a byte twice
        // until `reset`/`free_all`, which need `&mut self` and so cannot overlap this borrow.
        unsafe {
            p.write(value);
            Ok(&mut *p)
        }
    }

    fn alloc_slice_copy<T: Copy>(&self, src: &[T]) -> Result<&mut [T], ArenaFull> {
        let bytes = size_of::<T>().saturating_mul(src.len());
        let p = self.alloc_raw(bytes, align_of::<T>())?.cast::<T>();
        // SAFETY: p is aligned for T with room for src.len() elements, disjoint from `src` (arena memory).
        unsafe {
            p.copy_from_nonoverlapping(src.as_ptr(), src.len());
            Ok(std::slice::from_raw_parts_mut(p, src.len()))
        }
    }

    fn reset(&mut self) {
        self.high_water = self.high_water.max(self.used.get());
        self.used.set(0);
    }
}

macro_rules! arena_api {
    ($name:ident, $release:ident, $what:literal) => {
        impl $name {
            /// Allocates the whole buffer now.
            pub fn new(capacity_bytes: usize) -> Self {
                Self(Bump::new(capacity_bytes))
            }
            /// Moves `value` into the arena. Fails with `ArenaFull`; never grows.
            pub fn alloc<T>(&self, value: T) -> Result<&mut T, ArenaFull> {
                self.0.alloc(value)
            }
            /// Copies a slice into the arena.
            pub fn alloc_slice_copy<T: Copy>(&self, src: &[T]) -> Result<&mut [T], ArenaFull> {
                self.0.alloc_slice_copy(src)
            }
            #[doc = concat!("Invalidates every reference at once. Needs `&mut self`: ", $what)]
            pub fn $release(&mut self) {
                self.0.reset();
            }
            pub fn used(&self) -> usize {
                self.0.used.get()
            }
            pub fn capacity(&self) -> usize {
                self.0.buf.len()
            }
            /// Largest `used` seen before any release (tune capacity with this).
            pub fn high_water(&self) -> usize {
                self.0.high_water.max(self.0.used.get())
            }
        }
    };
}

/// Scratch memory, reset every frame.
pub struct FrameArena(Bump);
/// Memory for one zone or level, freed as a whole.
pub struct ZoneArena(Bump);

arena_api!(FrameArena, reset, "no frame reference can outlive it.");
arena_api!(ZoneArena, free_all, "no zone reference can outlive it.");

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::measure::{section_begin, section_end};

    #[test]
    fn alignment_is_correct_for_mixed_types() {
        let a = FrameArena::new(256);
        let _ = a.alloc(1u8).unwrap();
        let x = a.alloc(7u64).unwrap();
        assert_eq!(x as *mut u64 as usize % align_of::<u64>(), 0);
        let _ = a.alloc(1u8).unwrap();
        #[repr(align(64))]
        struct Big(#[allow(dead_code)] u8);
        let b = a.alloc(Big(1)).unwrap();
        assert_eq!(b as *mut Big as usize % 64, 0);
        let s = a.alloc_slice_copy(&[1u32, 2, 3]).unwrap();
        assert_eq!((s.as_ptr() as usize % 4, s), (0, &mut [1u32, 2, 3][..]));
    }

    #[test]
    fn exhaustion_is_an_error_and_never_grows() {
        let a = FrameArena::new(16);
        a.alloc([0u8; 10]).unwrap();
        let e = a.alloc([0u8; 10]).unwrap_err();
        assert_eq!((e.requested, e.capacity), (10, 16));
        assert_eq!(a.capacity(), 16);
        let err = AngineError::from(e);
        assert_eq!(err.info.code, "E0200");
        assert!(a.alloc(1u8).is_ok(), "a failed request must not consume space");
    }

    #[test]
    fn reset_reuses_memory_and_tracks_high_water() {
        let mut a = FrameArena::new(64);
        a.alloc([1u8; 40]).unwrap();
        a.reset();
        assert_eq!(a.used(), 0);
        a.alloc([1u8; 8]).unwrap();
        assert_eq!(a.high_water(), 40);
        let mut z = ZoneArena::new(8);
        z.alloc(1u64).unwrap();
        assert!(z.alloc(1u8).is_err());
        z.free_all();
        assert!(z.alloc(1u8).is_ok());
    }

    #[test]
    fn zero_sized_and_zero_capacity() {
        let a = FrameArena::new(0);
        a.alloc(()).unwrap();
        assert!(a.alloc(1u8).is_err());
    }

    #[test]
    fn alloc_does_not_touch_the_heap() {
        let mut a = FrameArena::new(1024);
        section_begin();
        for _ in 0..10 {
            a.alloc(3.0f32).unwrap();
            a.alloc_slice_copy(&[1u16, 2, 3]).unwrap();
            a.reset();
        }
        assert_eq!(section_end(), 0);
    }
}

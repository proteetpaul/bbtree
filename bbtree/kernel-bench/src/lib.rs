//! Integer map operations compiled for x86_64-unknown-none. The host owns the
//! map storage and supplies page allocation; no Rust values cross the ABI.
#![no_std]

use bbtree::{AllocError, Allocator, Auto, unsync::BBTreeMap};
use core::{alloc::Layout, hint::black_box, ptr::NonNull, slice};

unsafe extern "C" {
    fn scalar_host_allocate(size: usize, align: usize) -> *mut u8;
    fn scalar_host_deallocate(ptr: *mut u8, size: usize, align: usize);
}

#[derive(Clone)]
struct HostAllocator;

// SAFETY: the host callbacks implement the Allocator contract, including
// zeroing, alignment, matching deallocation, and never unwinding.
unsafe impl Allocator for HostAllocator {
    fn allocate_zeroed(&self, layout: Layout) -> Result<NonNull<u8>, AllocError> {
        // SAFETY: the callback accepts nonzero layouts and returns a zeroed
        // allocation or null. The tree only requests nonzero layouts.
        NonNull::new(unsafe { scalar_host_allocate(layout.size(), layout.align()) })
            .ok_or(AllocError)
    }

    unsafe fn deallocate(&self, ptr: NonNull<u8>, layout: Layout) {
        // SAFETY: the caller gives back a live block from this allocator.
        unsafe { scalar_host_deallocate(ptr.as_ptr(), layout.size(), layout.align()) }
    }
}

type Map = BBTreeMap<u64, u64, Auto, HostAllocator>;

#[unsafe(no_mangle)]
pub extern "C" fn scalar_map_size() -> usize {
    size_of::<Map>()
}
#[unsafe(no_mangle)]
pub extern "C" fn scalar_map_align() -> usize {
    align_of::<Map>()
}

/// # Safety
/// `map` is uninitialized, writable, and aligned storage of `scalar_map_size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn scalar_map_init(map: *mut ()) {
    // SAFETY: the caller owns suitable uninitialized storage.
    unsafe { map.cast::<Map>().write(Map::new_in(HostAllocator)) };
}

/// # Safety
/// `map` points to an initialized map and is used exclusively until this call returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn scalar_map_drop(map: *mut ()) {
    // SAFETY: the caller passes a live map and never uses it again.
    unsafe { core::ptr::drop_in_place(map.cast::<Map>()) };
}

/// # Safety
/// `map` is a live, exclusively borrowed map. `keys` and `values` each point
/// to `len` initialized u64s, or are non-null and aligned for an empty slice.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn scalar_map_insert(
    map: *mut (),
    keys: *const u64,
    values: *const u64,
    len: usize,
) -> bool {
    // SAFETY: the caller guarantees the map and slices are valid and disjoint.
    let (map, keys, values) = unsafe {
        (
            &mut *map.cast::<Map>(),
            slice::from_raw_parts(keys, len),
            slice::from_raw_parts(values, len),
        )
    };
    for (&key, &value) in keys.iter().zip(values) {
        if map.try_insert(black_box(key), value).is_err() {
            return false;
        }
    }
    true
}

/// # Safety
/// `map` is live and not mutably borrowed. `keys` points to `len` initialized
/// u64s, or is non-null and aligned for an empty slice.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn scalar_map_get_sum(map: *const (), keys: *const u64, len: usize) -> u64 {
    // SAFETY: the caller guarantees the map and slice are valid for reading.
    let (map, keys) = unsafe { (&*map.cast::<Map>(), slice::from_raw_parts(keys, len)) };
    keys.iter().fold(0_u64, |sum, key| {
        sum.wrapping_add(map.get(black_box(key)).copied().unwrap_or(0))
    })
}

/// # Safety
/// `map` points to a live map with no concurrent mutation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn scalar_map_iter_sum(map: *const ()) -> u64 {
    // SAFETY: the caller guarantees that the map is valid for reading.
    let map = unsafe { &*map.cast::<Map>() };
    let mut entries = map.iter();
    let mut sum = 0_u64;
    #[allow(clippy::while_let_on_iterator)]
    while let Some((_, value)) = entries.next() {
        sum = sum.wrapping_add(*value);
    }
    sum
}

/// # Safety
/// `map` points to a live map with no concurrent mutation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn scalar_map_len(map: *const ()) -> usize {
    // SAFETY: the caller guarantees that the map is valid for reading.
    unsafe { (&*map.cast::<Map>()).len() }
}

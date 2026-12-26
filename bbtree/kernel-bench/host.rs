//! The portable diagnostic's u64 workload, timing the freestanding map.
use std::{
    alloc::{self, Layout},
    hint::black_box,
    ptr::NonNull,
    time::Instant,
};

unsafe extern "C" {
    fn scalar_map_size() -> usize;
    fn scalar_map_align() -> usize;
    fn scalar_map_init(map: *mut ());
    fn scalar_map_drop(map: *mut ());
    fn scalar_map_insert(map: *mut (), keys: *const u64, values: *const u64, len: usize) -> bool;
    fn scalar_map_get_sum(map: *const (), keys: *const u64, len: usize) -> u64;
    fn scalar_map_iter_sum(map: *const ()) -> u64;
    fn scalar_map_len(map: *const ()) -> usize;
}

/// Called by the freestanding map for zeroed pages.
///
/// # Safety
/// `size` and `align` must describe a valid, nonzero layout.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn scalar_host_allocate(size: usize, align: usize) -> *mut u8 {
    // SAFETY: bbtree supplies a valid nonzero Layout, and alloc_zeroed does not unwind.
    unsafe { alloc::alloc_zeroed(Layout::from_size_align_unchecked(size, align)) }
}

/// Takes back a page allocated by scalar_host_allocate.
///
/// # Safety
/// `ptr` must be a live allocation from scalar_host_allocate with this layout.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn scalar_host_deallocate(ptr: *mut u8, size: usize, align: usize) {
    // SAFETY: bbtree returns each live page with its original layout.
    unsafe { alloc::dealloc(ptr, Layout::from_size_align_unchecked(size, align)) }
}

// The freestanding alloc error handler cannot be linked alongside the host's
// Rust alloc runtime. The build aliases that one symbol to this abort handler.
#[unsafe(no_mangle)]
pub extern "C" fn scalar_host_alloc_error() -> ! {
    std::process::abort()
}

struct ScalarMap {
    ptr: NonNull<()>,
    layout: Layout,
}

impl ScalarMap {
    fn new() -> Self {
        // SAFETY: the size and alignment are produced by the same freestanding type.
        let layout =
            unsafe { Layout::from_size_align(scalar_map_size(), scalar_map_align()).unwrap() };
        // SAFETY: layout is nonzero and valid; null is handled as allocation failure.
        let ptr = NonNull::new(unsafe { alloc::alloc(layout) }.cast::<()>())
            .unwrap_or_else(|| alloc::handle_alloc_error(layout));
        // SAFETY: ptr refers to suitably sized, aligned and uninitialized storage.
        unsafe { scalar_map_init(ptr.as_ptr()) };
        Self { ptr, layout }
    }
    fn insert(&mut self, keys: &[u64], values: &[u64]) {
        assert_eq!(keys.len(), values.len());
        // SAFETY: the map is exclusively borrowed and both slices have the same length.
        assert!(unsafe {
            scalar_map_insert(
                self.ptr.as_ptr(),
                keys.as_ptr(),
                values.as_ptr(),
                keys.len(),
            )
        });
    }
    fn get_sum(&self, keys: &[u64]) -> u64 {
        // SAFETY: the map and slice remain live and unmodified for the call.
        unsafe { scalar_map_get_sum(self.ptr.as_ptr(), keys.as_ptr(), keys.len()) }
    }
    fn iter_sum(&self) -> u64 {
        // SAFETY: the map remains live and unmodified for the call.
        unsafe { scalar_map_iter_sum(self.ptr.as_ptr()) }
    }
    fn len(&self) -> usize {
        // SAFETY: the map remains live and unmodified for the call.
        unsafe { scalar_map_len(self.ptr.as_ptr()) }
    }
}
impl Drop for ScalarMap {
    fn drop(&mut self) {
        // SAFETY: this is the sole owner of the live map and its backing allocation.
        unsafe {
            scalar_map_drop(self.ptr.as_ptr());
            alloc::dealloc(self.ptr.as_ptr().cast(), self.layout);
        }
    }
}

struct Workload {
    keys: Vec<u64>,
    probes: Vec<u64>,
    values: Vec<u64>,
    expected: u64,
}
impl Workload {
    fn mix(mut value: u64) -> u64 {
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ (value >> 31)
    }
    fn new(size: usize, operation: &str) -> Self {
        let keys: Vec<_> = (0..size).map(|i| Self::mix(i as u64)).collect();
        let values: Vec<_> = (1..=size).map(|value| value as u64).collect();
        let count = match operation {
            "iterate_next" => 0,
            "random_insert" => size / 4,
            _ => size,
        };
        let mut expected = if operation == "iterate_next" {
            values
                .iter()
                .fold(0_u64, |sum, value| sum.wrapping_add(*value))
        } else {
            0
        };
        let probes = (0..count)
            .map(|index| {
                if operation == "get_hit" {
                    let rank = ((u128::from(Self::mix(index as u64 ^ 0xcafe_f00d)) * size as u128)
                        >> 64) as usize;
                    expected = expected.wrapping_add(rank as u64 + 1);
                    keys[rank]
                } else {
                    Self::mix((size + index) as u64)
                }
            })
            .collect();
        Self {
            keys,
            probes,
            values,
            expected,
        }
    }
    fn run(&self, operation: &str) {
        let mut map = ScalarMap::new();
        map.insert(&self.keys, &self.values);
        assert_eq!(map.len(), self.keys.len());
        let insert_values = vec![1; self.probes.len()];
        let count = if operation == "iterate_next" {
            self.keys.len()
        } else {
            self.probes.len()
        };
        let start = Instant::now();
        let checksum = match operation {
            "random_insert" => {
                map.insert(&self.probes, &insert_values);
                0
            }
            "iterate_next" => map.iter_sum(),
            _ => map.get_sum(&self.probes),
        };
        let elapsed = start.elapsed();
        black_box(checksum);
        let inserted = if operation == "random_insert" {
            self.probes.len()
        } else {
            0
        };
        assert_eq!(map.len(), self.keys.len() + inserted);
        assert_eq!(checksum, self.expected);
        if inserted != 0 {
            assert_eq!(map.get_sum(&self.probes), inserted as u64);
        }
        println!(
            "u64,bbtree-kernel-scalar,{operation},{},{count},{:.3},{checksum}",
            self.keys.len(),
            elapsed.as_nanos() as f64 / count as f64
        );
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let operation = args
        .next()
        .expect("operation: get_hit, get_miss, random_insert or iterate_next");
    assert!(["get_hit", "get_miss", "random_insert", "iterate_next"].contains(&operation.as_str()));
    let size: usize = args.next().map_or(2_000_000, |size| size.parse().unwrap());
    assert!((4..=usize::MAX / 2).contains(&size));
    assert!(args.next().is_none(), "unexpected extra argument");
    Workload::new(size, &operation).run(&operation);
}

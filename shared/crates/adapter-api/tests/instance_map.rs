//! The map an adapter keeps its machines in: looked up for every emulated instruction, so it does not use the default hasher.

use std::hash::{BuildHasher, RandomState};

use adapter_api::{HandleHash, InstanceMap};

#[test]
fn a_handle_hashes_the_same_in_every_map_and_neighbours_differ_at_both_ends() {
    let a = HandleHash::default();
    let b = HandleHash::default();
    assert_eq!(a.hash_one(7u64), b.hash_one(7u64));
    assert_ne!(a.hash_one(7u64), RandomState::new().hash_one(7u64));
    // the table takes the bucket from the low bits and a tag from the top seven
    let (one, two) = (a.hash_one(1u64), a.hash_one(2u64));
    assert_ne!(one & 0xFF, two & 0xFF);
    assert_ne!(one >> 57, two >> 57);
}

#[test]
fn many_handles_are_kept_apart() {
    let mut map: InstanceMap<u64> = InstanceMap::default();
    for handle in 1..=1000u64 {
        map.insert(handle, handle * 3);
    }
    assert_eq!(map.len(), 1000);
    assert!((1..=1000u64).all(|h| map.get(&h) == Some(&(h * 3))));
    assert_eq!(map.remove(&500), Some(1500));
    assert_eq!(map.get(&500), None);
}

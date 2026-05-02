use compression_lab::algorithms::lzw;

#[test]
fn dictionary_saturation_then_static_tail() {
    // 100 KiB of pseudo-random bytes — easily large enough to saturate the
    // 12-bit dictionary, exercising the "no more entries" branch.
    let mut data = Vec::with_capacity(100_000);
    let mut s: u64 = 0xDEAD_BEEF_CAFE_BABE;
    for _ in 0..100_000 {
        s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        data.push((s >> 56) as u8);
    }
    let e = lzw::encode(&data);
    assert_eq!(lzw::decode(&e).unwrap(), data);
}

use compression_lab::algorithms::huffman;

#[test]
fn large_pseudorandom_roundtrip() {
    let mut data = Vec::with_capacity(50_000);
    let mut s: u32 = 0x1234_5678;
    for _ in 0..50_000 {
        s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        data.push((s >> 16) as u8);
    }
    let e = huffman::encode(&data);
    assert_eq!(huffman::decode(&e).unwrap(), data);
}

#[test]
fn lorem_ipsum_compresses() {
    let mut data = Vec::new();
    let lorem = b"Lorem ipsum dolor sit amet, consectetur adipiscing elit. \
                  Sed do eiusmod tempor incididunt ut labore et dolore magna aliqua. ";
    for _ in 0..200 {
        data.extend_from_slice(lorem);
    }
    let e = huffman::encode(&data);
    assert_eq!(huffman::decode(&e).unwrap(), data);
    assert!(e.len() * 2 < data.len());
}

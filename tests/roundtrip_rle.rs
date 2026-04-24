use compression_lab::algorithms::rle;

#[test]
fn long_alternating_pattern() {
    let mut data = Vec::new();
    for i in 0..4096 {
        // mix of runs and literals
        let n = (i % 7) + 1;
        for _ in 0..n {
            data.push((i % 251) as u8);
        }
    }
    let e = rle::encode(&data);
    assert_eq!(rle::decode(&e).unwrap(), data);
}

#[test]
fn all_zero_compresses_dramatically() {
    let data = vec![0u8; 10_000];
    let e = rle::encode(&data);
    assert!(e.len() < data.len() / 50);
}

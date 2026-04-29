use compression_lab::algorithms::lz77;

#[test]
fn binary_data_with_local_repetition() {
    let mut data = Vec::new();
    for i in 0..2_000u32 {
        data.extend_from_slice(&i.to_le_bytes());
        if i % 17 == 0 {
            data.extend_from_slice(b"-marker-");
        }
    }
    let e = lz77::encode(&data);
    assert_eq!(lz77::decode(&e).unwrap(), data);
}

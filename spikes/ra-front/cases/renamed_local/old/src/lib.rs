pub fn size(o: Option<u32>) -> u32 {
    match o {
        Some(value) => value,
        None => 0,
    }
}

pub fn lookup(k: u32) -> Option<u32> {
    k.checked_sub(1)
}

pub fn get(k: u32) -> u32 {
    let option = lookup(k);
    option.unwrap_or(0)
}

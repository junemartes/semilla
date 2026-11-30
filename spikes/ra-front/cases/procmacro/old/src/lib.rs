use mac::{Count, twice};

#[derive(Count, Clone)]
pub struct Point {
    pub x: u32,
}

#[twice]
pub fn base() -> u32 {
    3
}

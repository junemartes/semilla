pub mod a {
    pub fn norm(x: u32) -> u32 { x }
    pub fn fast(x: u32) -> u32 { x }
}

pub mod b {
    pub fn norm(x: u32) -> u32 { x + 1 }
    pub fn fast(x: u32) -> u32 { x + 1 }
}

use crate::b::fast;

pub fn run(x: u32) -> u32 {
    fast(x)
}

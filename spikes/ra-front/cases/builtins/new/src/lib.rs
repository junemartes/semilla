pub fn a() -> String {
    format!("{} {}", line!(), cfg!(test))
}

pub const T: &str = include_str!("data.txt");

#[cfg(feature = "nope")]
macro_rules! off { () => { 1 } }

#[cfg(feature = "nope")]
pub fn gone() -> u32 { 2 << 1 }

macro_rules! bad { ($a:ident) => { $a * 2 } }

pub fn b(x: u32) -> u32 {
    bad!(x + 1) + x << 1
}

macro_rules! scale {
    ($a:expr) => {
        $a << 1
    };
}

pub fn one(x: u32) -> u32 {
    scale!(x + 0)
}

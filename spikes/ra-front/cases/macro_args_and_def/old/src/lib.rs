macro_rules! scale {
    ($a:expr) => {
        $a * 2
    };
}

pub fn one(x: u32) -> u32 {
    scale!(x)
}

macro_rules! dbl {
    ($a:expr) => {
        $a << 1
    };
}

pub fn one(x: u32) -> u32 {
    dbl!(x)
}

pub fn two(y: u32) -> u32 {
    dbl!(y + 1)
}

pub fn three(z: u32) -> u32 {
    dbl!(z) + 7
}

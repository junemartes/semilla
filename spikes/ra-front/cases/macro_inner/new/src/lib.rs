macro_rules! inner {
    ($a:expr) => {
        $a << 1
    };
}

macro_rules! outer {
    ($b:expr) => {
        inner!($b) + 1
    };
}

pub fn one(x: u32) -> u32 {
    outer!(x)
}

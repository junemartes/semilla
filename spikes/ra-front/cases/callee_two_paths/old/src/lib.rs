pub mod shop {
    pub fn fee(x: u32) -> u32 {
        x / 10
    }

    pub fn web(x: u32) -> u32 {
        crate::shop::fee(x)
    }
}

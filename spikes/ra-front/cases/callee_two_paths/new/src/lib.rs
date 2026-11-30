pub mod shop {
    pub fn fee(x: u32) -> u32 {
        x / 10
    }

    pub fn low_fee(x: u32) -> u32 {
        x / 20
    }

    pub fn web(x: u32) -> u32 {
        low_fee(x)
    }
}

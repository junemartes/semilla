pub struct Cart {
    pub items: Vec<u32>,
}

pub fn reset(c: &mut Cart) {
    c.items.truncate(0);
}

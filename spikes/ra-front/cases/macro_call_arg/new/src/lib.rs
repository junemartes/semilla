pub fn f(x: u32) -> u32 { x + 1 }

#[test]
fn t() {
    let x = 1;
    assert_eq!(f(x) << 1, 4);
}

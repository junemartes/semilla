//! The test of the limit of lines of the review view: the limit holds for each inner item.

use crate::tests_review::View;

const PG: View = View {
    old: &[(
        "src/lib.rs",
        r"pub fn base() -> u32 {
    1
}
",
    )],
    new: &[(
        "src/lib.rs",
        r"pub fn base() -> u32 {
    1
}

pub struct Sum {
    items: Vec<u32>,
}

impl Sum {
    pub fn small(&self) -> usize {
        self.items.len()
    }

    pub fn total(&self) -> Option<u32> {
        let mut total = 0;
        let first = self.items.first()?;
        total += 0;
        total += 1;
        total += 2;
        total += 3;
        total += 4;
        total += 5;
        total += 6;
        total += 7;
        total += 8;
        total += 9;
        total += 10;
        total += 11;
        total += 12;
        total += 13;
        total += 14;
        total += 15;
        total += 16;
        total += 17;
        total += 18;
        total += 19;
        total += 20;
        total += 21;
        total += 22;
        total += 23;
        total += 24;
        total += 25;
        total += 26;
        total += 27;
        total += 28;
        total += 29;
        total += 30;
        total += 31;
        total += 32;
        total += 33;
        total += 34;
        total += 35;
        total += 36;
        total += 37;
        total += 38;
        total += 39;
        if total == 0 {
            return None;
        }
        Some(total + first)
    }
}

pub fn fill() -> Vec<u32> {
    let mut out = Vec::new();
    out.push(0);
    out.push(1);
    out.push(2);
    out.push(3);
    out.push(4);
    out.push(5);
    out.push(6);
    out.push(7);
    out.push(8);
    out.push(9);
    out.push(10);
    out.push(11);
    out.push(12);
    out.push(13);
    out.push(14);
    out.push(15);
    out.push(16);
    out.push(17);
    out.push(18);
    out.push(19);
    out.push(20);
    out.push(21);
    out.push(22);
    out.push(23);
    out.push(24);
    out.push(25);
    out.push(26);
    out.push(27);
    out.push(28);
    out.push(29);
    out.push(30);
    out.push(31);
    out.push(32);
    out.push(33);
    out.push(34);
    out.push(35);
    out.push(36);
    out.push(37);
    out.push(38);
    out.push(39);
    out.push(base());
    out
}
",
    )],
    intent: r#"step "A new type Sum sums its items, and a new function fills a list." {
    file "src/lib.rs" {
        add struct Sum
        add impl { Sum }
        add fn fill
    }
}
"#,
};

const PG_VIEW: &str = r#"review: 1 files; 3 statements (add 3); lines: new 102, removed 0, changed -0 +0, moved 0, copied 0
flags: none

contents:
step "A new type Sum sums its items, and a new function fills a list."
  [1] add struct Sum  (new 3)
  [2] add impl { Sum }  (new 53)
  [3] add fn fill  (new 45)

step "A new type Sum sums its items, and a new function fills a list."
  file "src/lib.rs"
    [1] add struct Sum
        + src/lib.rs:5-7 struct Sum
        +    5  pub struct Sum {
        +    6      items: Vec<u32>,
        +    7  }
    [2] add impl { Sum }
        + src/lib.rs:9-62 impl Sum
        +    9  impl Sum {
        +   10      pub fn small(&self) -> usize {
        +   11          self.items.len()
        +   12      }
               … 1 more line
        +   14      pub fn total(&self) -> Option<u32> {
        +   15          let mut total = 0;
        +   16          let first = self.items.first()?;
        +   17          total += 0;
        +   18          total += 1;
        +   19          total += 2;
        +   20          total += 3;
        +   21          total += 4;
        +   22          total += 5;
        +   23          total += 6;
               … 34 more lines
        +   58              return None;
               … 4 more lines
    [3] add fn fill
        + src/lib.rs:64-108 fn fill
        +   64  pub fn fill() -> Vec<u32> {
        +   65      let mut out = Vec::new();
        +   66      out.push(0);
        +   67      out.push(1);
        +   68      out.push(2);
        +   69      out.push(3);
        +   70      out.push(4);
        +   71      out.push(5);
        +   72      out.push(6);
        +   73      out.push(7);
               … 35 more lines
"#;

/// The limit holds for each item by itself: a small method of a large impl shows in full, a large method and a large function show their first lines and their marked lines.
#[test]
fn the_limit_of_lines_holds_for_each_inner_item() {
    assert_eq!(PG.folded(), PG_VIEW);
}

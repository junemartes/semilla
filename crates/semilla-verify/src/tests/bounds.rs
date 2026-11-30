//! The table of the test of a bound change with an equal set of predicates.

/// (the old text, the new text, the fact text)
pub(super) const NEUTRAL_BOUND_CASES: [(&str, &str, &str); 19] = [
    // A function: the order, and the move to the `where` clause.
    (
        "pub fn limit<A: Clone + Debug, B: Debug>(a: A, b: B) -> A {",
        "pub fn limit<A: Debug + Clone, B: Debug>(a: A, b: B) -> A {",
        "bounds of `demo::limit`: order only",
    ),
    (
        "pub fn limit<A: Clone + Debug, B: Debug>(a: A, b: B) -> A {",
        "pub fn limit<A, B>(a: A, b: B) -> A\nwhere\n    A: Clone + Debug,\n    B: Debug,\n{",
        "bounds of `demo::limit`: moved to the `where` clause",
    ),
    // A method.
    (
        "pub fn get<U: Debug + Clone>(&self, u: U) -> U {",
        "pub fn get<U: Clone + Debug>(&self, u: U) -> U {",
        "bounds of `demo::Show::get`: order only",
    ),
    (
        "pub fn get<U: Debug + Clone>(&self, u: U) -> U {",
        "pub fn get<U>(&self, u: U) -> U\n    where\n        U: Debug,\n        U: Clone,\n    {",
        "bounds of `demo::Show::get`: moved to the `where` clause",
    ),
    // A struct and an enum.
    (
        "pub struct Show<T: AsRef<str> + Clone>(pub T);",
        "pub struct Show<T: Clone + AsRef<str>>(pub T);",
        "bounds of `demo::Show`: order only",
    ),
    (
        "pub struct Show<T: AsRef<str> + Clone>(pub T);",
        "pub struct Show<T>(pub T)\nwhere\n    T: AsRef<str> + Clone;",
        "bounds of `demo::Show`: moved to the `where` clause",
    ),
    (
        "pub enum Pick<A: Clone + Debug, B = u8> {",
        "pub enum Pick<A: Debug + Clone, B = u8> {",
        "bounds of `demo::Pick`: order only",
    ),
    // An impl and a trait impl.
    (
        "impl<T: AsRef<str> + Clone> Show<T> {",
        "impl<T: Clone + AsRef<str>> Show<T> {",
        "bounds of `demo::impl Show`: order only",
    ),
    (
        "impl<T: AsRef<str> + Clone> Show<T> {",
        "impl<T> Show<T>\nwhere\n    T: AsRef<str> + Clone,\n{",
        "bounds of `demo::impl Show`: moved to the `where` clause",
    ),
    (
        "impl<T: AsRef<str> + Clone> Display for Show<T> {",
        "impl<T: Clone + AsRef<str>> Display for Show<T> {",
        "bounds of `demo::impl <Show as Display>`: order only",
    ),
    (
        "impl<T: AsRef<str> + Clone> Display for Show<T> {",
        "impl<T> Display for Show<T>\nwhere\n    T: AsRef<str>,\n    T: Clone,\n{",
        "bounds of `demo::impl <Show as Display>`: moved to the `where` clause",
    ),
    // A trait method.
    (
        "fn snake<T: Clone + Debug>(&self, t: T) -> T;",
        "fn snake<T: Debug + Clone>(&self, t: T) -> T;",
        "bounds of `demo::Snake::snake`: order only",
    ),
    (
        "fn snake<T: Clone + Debug>(&self, t: T) -> T;",
        "fn snake<T>(&self, t: T) -> T\n    where\n        T: Clone + Debug;",
        "bounds of `demo::Snake::snake`: moved to the `where` clause",
    ),
    // The order of the predicates of a `where` clause, and a move out of the clause.
    (
        "        I: Iterator,\n        I::Item: Debug;",
        "        I::Item: Debug,\n        I: Iterator;",
        "bounds of `demo::Snake::each`: order only",
    ),
    (
        "fn each<I>(&self, it: I) -> usize\n    where\n        I: Iterator,\n        I::Item: Debug;",
        "fn each<I: Iterator>(&self, it: I) -> usize\n    where\n        I::Item: Debug;",
        "bounds of `demo::Snake::each`: moved out of the `where` clause",
    ),
    // A lifetime bound, `?Sized`, and a `for<'a>` binder stay a part of the bound.
    (
        "pub fn lives<'a, 'b: 'a, T: 'a + ?Sized>(x: &'a T, y: &'b u8) -> &'a T {",
        "pub fn lives<'a, 'b, T: ?Sized + 'a>(x: &'a T, y: &'b u8) -> &'a T\nwhere\n    'b: 'a,\n{",
        "bounds of `demo::lives`: moved to the `where` clause",
    ),
    (
        "    F: for<'a> Fn(&'a u8) + Clone,",
        "    F: Clone + for<'a> Fn(&'a u8),",
        "bounds of `demo::calls`: order only",
    ),
    // One of two bounds with the same tokens at the end goes out of the clause. The net of
    // the changed text must not make a second fact.
    (
        "pub fn walk<F, G>(s: &str, mut f: F, mut g: G, n: &mut fmt::Formatter) -> fmt::Result\nwhere\n    F: FnMut(&str, &mut fmt::Formatter) -> fmt::Result,\n",
        "pub fn walk<F: FnMut(&str, &mut fmt::Formatter) -> fmt::Result, G>(s: &str, mut f: F, mut g: G, n: &mut fmt::Formatter) -> fmt::Result\nwhere\n",
        "bounds of `demo::walk`: moved out of the `where` clause",
    ),
    // The same predicate two times: the set is equal.
    (
        "pub fn limit<A: Clone + Debug, B: Debug>(a: A, b: B) -> A {",
        "pub fn limit<A: Clone + Debug, B: Debug + Debug>(a: A, b: B) -> A {",
        "bounds of `demo::limit`: a duplicate bound only",
    ),
];

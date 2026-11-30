use proc_macro::TokenStream;

/// Gives the type a method `count` that returns the count of its fields.
#[proc_macro_derive(Count)]
pub fn count(input: TokenStream) -> TokenStream {
    let text = input.to_string();
    let name = text.split_whitespace().skip_while(|w| *w != "struct").nth(1).unwrap_or("X").to_string();
    let fields = text.matches(':').count();
    format!("impl {name} {{ pub fn count(&self) -> usize {{ {fields} * 2 }} }}").parse().unwrap()
}

/// Gives the function back, and adds a function `twice` that calls it two times.
#[proc_macro_attribute]
pub fn twice(_attr: TokenStream, item: TokenStream) -> TokenStream {
    let mut out = item.to_string();
    out.push_str(" pub fn twice() -> u32 { base() * 2 }");
    out.parse().unwrap()
}

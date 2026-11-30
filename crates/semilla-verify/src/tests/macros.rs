//! The helpers of the test of the fact of a macro call that makes items: a call of the
//! macro `same` that makes a `PartialEq` impl of `AsKebabCase`.

use super::*;

/// The compare of the `eq` body of the impl that the call `same!(ty)` makes.
pub(super) fn eq_body(ty: &str, status: BodyStatus) -> BodyComparison {
    body(
        &format!("<demo::AsKebabCase<{ty}> as core::cmp::PartialEq>::eq"),
        "src/lib.rs",
        11,
        status,
    )
}

/// The report of the step from `before` to `after` with the compares `bodies` and the made
/// items of the two sides.
pub(super) fn run_same_step(before: &str, after: &str, bodies: Vec<BodyComparison>) -> StepReport {
    let none = || [BTreeSet::new(), BTreeSet::new()];
    let both = |before: &str, after: &str| Some([same_data(before), same_data(after)]);
    // The compiler: each item is public.
    Compiled {
        texts: [before, after],
        records: [all_public(), all_public()],
    }
    .check(vec![], &MacroBodies(bodies, none(), both(before, after)), true)
}

/// The API level of the same impl with no macro: a new or a removed trait impl of a public
/// type.
pub(super) fn assert_direct_impl_api_levels() {
    let direct =
        format!("{KEBAB}impl PartialEq for AsKebabCase<&str> {{\n    fn eq(&self, other: &Self) -> bool {{\n        self.0 == other.0\n    }}\n}}\n");
    let run_derived = |before: &str, after: &str, bodies: &[(&str, BodyStatus)]| {
        Compiled {
            texts: [before, after],
            records: [all_public(), all_public()],
        }
        .run(vec![], bodies, true)
    };
    let report = run_derived(KEBAB, &direct, &[]);
    assert_eq!(report.api_level.as_deref(), Some("minor"), "{report:#?}");
    assert_eq!(report.api_changes, ["`AsKebabCase<&str>` now has `PartialEq`"], "{report:#?}");
    let report = run_derived(&direct, KEBAB, &[]);
    assert_eq!(
        (report.api_level.as_deref(), &report.api_changes[..]),
        (
            Some("major"),
            &["`AsKebabCase<&str>` no longer has `PartialEq` (the public API can change)".to_string()][..]
        ),
        "{report:#?}"
    );
}

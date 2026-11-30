//! The command `expand`: each expansion of the version, with the chain of its calls and the
//! origin of each token.

use ra_ap_hir::Semantics;

use crate::load::Version;
use crate::origin::Origins;
use crate::sites::Walk;

pub(crate) struct Expand;

impl Expand {
    pub(crate) fn run(version: &Version) -> anyhow::Result<()> {
        ra_ap_hir::attach_db(&version.db, || Self::print(version));
        Ok(())
    }

    fn print(version: &Version) {
        let sema = Semantics::new(&version.db);
        let walk = Walk { version, sema: &sema };
        let origins = Origins { sema: &sema, version };
        // With `RA_FRONT_FILE`, only the expansions whose call is in that file.
        let only = std::env::var("RA_FRONT_FILE").ok();
        walk.roots()
            .iter()
            .filter(|root| sema.hir_file_for(root).macro_file().is_some())
            .filter(|root| only.as_ref().is_none_or(|file| walk.place(root).starts_with(file.as_str())))
            .for_each(|root| {
            println!("expansion: `{}`", crate::fit::tokens_text(root));
            origins.of_node(root).iter().for_each(|line| println!("    {line}"));
        });
    }
}

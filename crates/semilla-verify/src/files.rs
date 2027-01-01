//! The build script of a changed file.

use semilla_syntax::Workspace;

/// The member crate whose build script has this file: the root file of the `custom-build`
/// target (cargo names it: `package.build`, else `build.rs`), a module file of the build script,
/// or a file that the build script includes with `include!`. The file name does not decide.
pub fn build_script_of(workspace: &Workspace, file: &str) -> Option<String> {
    workspace
        .code_files
        .get(file)
        .filter(|code| code.is_build_script() && !code.outside)
        .map(|code| code.package.clone())
}

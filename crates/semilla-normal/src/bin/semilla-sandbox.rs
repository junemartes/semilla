//! The launcher of a build process: it applies the sandbox and the process group set-up to
//! itself, and then it starts the build program with `exec`. See `semilla_normal::sandbox`.

fn main() {
    semilla_normal::sandbox::Launcher::main()
}

//! The git-derived version of a non-release build (docs/design/
//! dev-version.md D10). The relay is never a preview build.

fn main() {
    build_version::emit(false);
}

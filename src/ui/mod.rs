pub mod ds;
pub mod errors;
mod legacy;
pub mod shown;
pub mod vm;
pub mod widgets;
pub mod windows;

pub use legacy::screens;
pub use legacy::shell::AppShell;

// The screens still name the shell by its old path.
use legacy::shell as app_shell;

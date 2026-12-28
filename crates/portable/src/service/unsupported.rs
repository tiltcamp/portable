//! Everywhere else.

use super::*;

pub fn registered(_: &Service) -> bool {
    false
}
pub fn register(_: &Service, _: &[String]) -> Result<()> {
    bail!("background services aren't supported on this system; use `portable serve`")
}
pub use self::unregister as stop;

pub fn unregister(_: &Service) -> Result<()> {
    Ok(())
}

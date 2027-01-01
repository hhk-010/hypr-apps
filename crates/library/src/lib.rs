//! The vault's library as rLibrary shows it on the PC and rRemote on the
//! phone: the records in `02 Library/` (`record`), read from and written to
//! their frontmatter by the vault's own rules (`frontmatter`), which of them are
//! shown and in what order (`shelf`), and their covers (`cover`), fetched once
//! for both. Changing a record is rLibrary's alone.

pub mod cover;
pub mod frontmatter;
pub mod record;
pub mod shelf;

#[cfg(any(test, feature = "testing"))]
pub mod testing;

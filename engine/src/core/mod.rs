pub mod arena;
pub mod error;
pub mod event;
pub mod input;
pub mod measure;
pub mod names;
pub mod pacing;
pub mod pool;
pub mod step;
pub mod system;

/// The one set of options for hand-written RON: `Some(..)` is never needed.
pub(crate) fn data_ron() -> ron::Options {
    ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
}

//! Derived interaction ownership. Overlay measurements and hit maps belong to UI FrameState.

/// Derived input ownership; no parallel stored mode flag or synchronization.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum InteractionOwner {
    Help,
    Picker,
    Prompt,
    Workflow,
    Prefix,
    Document,
}

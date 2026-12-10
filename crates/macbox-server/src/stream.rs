//! Per-session live stream (macbox-stream), mounted at `/v1/sessions/{id}/stream/`.

use crate::session::StreamMountFactory;

/// The production stream mount: one [`macbox_stream::StreamHub`] per session with default
/// polling settings. The hub only captures screenshots while someone is watching.
#[cfg(feature = "stream")]
pub fn default_stream_factory() -> Option<StreamMountFactory> {
    use std::sync::Arc;
    Some(Arc::new(|backend| {
        let hub = Arc::new(macbox_stream::StreamHub::new(
            backend,
            macbox_stream::StreamConfig::default(),
        ));
        macbox_stream::router(hub)
    }))
}

/// Built without the `stream` feature: no live stream routes.
#[cfg(not(feature = "stream"))]
pub fn default_stream_factory() -> Option<StreamMountFactory> {
    None
}

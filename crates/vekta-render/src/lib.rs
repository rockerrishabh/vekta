pub mod cpu;
pub mod gpu;
pub mod scene;

pub use cpu::CpuRenderer;
pub use gpu::{GpuRenderError, GpuRenderer};
pub use scene::{
    CameraState, MAX_ZOOM, MIN_ZOOM, PAGE_BORDER_COLOR, PAGE_SHADOW_COLOR, PASTEBOARD_COLOR,
    RectPreview, SELECTION_ACCENT, SceneSink, Viewport, render_document_to_sink,
};

/// Pixel comparison summary between two RGBA8 buffers (`vello_cpu` vs `vello_gpu`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageDiffStats {
    pub total_pixels: usize,
    pub differing_pixels: usize,
    pub max_channel_diff: u8,
}

/// Compares two same-sized RGBA8 buffers and counts pixels exceeding `tolerance` per channel.
pub fn compare_rgba_images(a: &[u8], b: &[u8], tolerance: u8) -> ImageDiffStats {
    assert_eq!(a.len(), b.len(), "RGBA buffers must have equal byte length");
    assert_eq!(a.len() % 4, 0, "RGBA buffer length must be a multiple of 4");

    let mut differing_pixels = 0usize;
    let mut max_channel_diff = 0u8;
    let total_pixels = a.len() / 4;

    for (pa, pb) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0.iter()) {
        let mut pixel_max = 0u8;
        for c in 0..4 {
            pixel_max = pixel_max.max(pa[c].abs_diff(pb[c]));
        }
        max_channel_diff = max_channel_diff.max(pixel_max);
        if pixel_max > tolerance {
            differing_pixels += 1;
        }
    }

    ImageDiffStats {
        total_pixels,
        differing_pixels,
        max_channel_diff,
    }
}

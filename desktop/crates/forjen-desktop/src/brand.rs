//! FORJEN's brand symbol, drawn from the vector masters in the repository's `brand/` folder (their one owner).
//! Each variant is decoded once; GPUI caches the rendered image by the bytes' hash.

use std::sync::{Arc, LazyLock};

use gpui_kit::{Image, ImageFormat};

static LIGHT: LazyLock<Arc<Image>> =
    LazyLock::new(|| Arc::new(Image::from_bytes(ImageFormat::Svg, include_bytes!("../../../../brand/logo/forjen-symbol.svg").to_vec())));
static DARK: LazyLock<Arc<Image>> =
    LazyLock::new(|| Arc::new(Image::from_bytes(ImageFormat::Svg, include_bytes!("../../../../brand/logo/forjen-symbol-dark.svg").to_vec())));

/// The symbol drawn for the current appearance: the indigo on light, its lighter tone on dark.
pub fn symbol(dark: bool) -> Arc<Image> {
    if dark { DARK.clone() } else { LIGHT.clone() }
}

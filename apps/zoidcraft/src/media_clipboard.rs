//! Native OS clipboard media import (images and file lists).

use super::*;

const MAX_CLIPBOARD_IMAGE_PIXEL_BYTES: usize = 256 * 1024 * 1024;

fn paste_requested(ctx: &egui::Context) -> bool {
    ctx.input(|input| {
        input.events.iter().any(|event| {
            matches!(event, egui::Event::Paste(_))
                || matches!(
                    event,
                    egui::Event::Key {
                        key: Key::V,
                        pressed: true,
                        repeat: false,
                        modifiers,
                        ..
                    } if modifiers.command_only()
                )
        })
    })
}

fn encode_clipboard_image_png(image: &arboard::ImageData<'_>) -> Result<Vec<u8>, String> {
    let width = u32::try_from(image.width).map_err(|_| "Clipboard image is too wide".to_owned())?;
    let height =
        u32::try_from(image.height).map_err(|_| "Clipboard image is too tall".to_owned())?;
    if width == 0 || height == 0 {
        return Err("Clipboard image is empty".to_owned());
    }
    let expected_len = image
        .width
        .checked_mul(image.height)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| "Clipboard image dimensions are too large".to_owned())?;
    if image.bytes.len() != expected_len {
        return Err("Clipboard image data is malformed".to_owned());
    }
    if expected_len > MAX_CLIPBOARD_IMAGE_PIXEL_BYTES {
        return Err("Clipboard image exceeds the 256 MiB import limit".to_owned());
    }

    let mut out = Vec::with_capacity((expected_len / 2).saturating_add(1024));
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|err| format!("Failed to encode clipboard image: {err}"))?;
        writer
            .write_image_data(image.bytes.as_ref())
            .map_err(|err| format!("Failed to encode clipboard image: {err}"))?;
    }
    Ok(out)
}

impl ZoidCraftApp {
    /// Imports files or pixels from the native clipboard when `Cmd/Ctrl+V` is pressed.
    /// Returns `true` only when clipboard media was consumed; non-empty text is deliberately
    /// left for the established project/text paste handlers.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn try_import_os_clipboard_media(&mut self, ctx: &egui::Context) -> bool {
        if ui::shortcuts::shortcut_input_blocked(ctx) || !paste_requested(ctx) {
            return false;
        }
        let Ok(mut clipboard) = arboard::Clipboard::new() else {
            return false;
        };
        let place_at_playhead = self.workspace.focused_panel == PanelFocus::Timeline;
        let mut consumed = false;

        if let Ok(files) = clipboard.get().file_list()
            && !files.is_empty()
        {
            let media_paths: Vec<PathBuf> = files
                .into_iter()
                .filter(|path| {
                    path.is_file() && classify_dropped_path(path) == DroppedFileKind::Media
                })
                .collect();
            if media_paths.is_empty() {
                self.show_toast("Clipboard contains no supported media files");
            } else if !self
                .offer_image_sequence_import_with_placement(media_paths.clone(), place_at_playhead)
            {
                self.import_media_paths_best_effort_with_placement(media_paths, place_at_playhead);
            }
            consumed = true;
        } else if clipboard
            .get()
            .text()
            .ok()
            .is_some_and(|text| !text.trim().is_empty())
        {
            return false;
        } else if let Ok(image) = clipboard.get().image() {
            match encode_clipboard_image_png(&image) {
                Ok(bytes) => {
                    if (bytes.len() as u64)
                        > zc_project::MAX_RETAINED_ASSET_BYTES
                            .saturating_sub(self.existing_embedded_asset_bytes())
                    {
                        self.show_toast(format!(
                            "Cannot import clipboard image: embedded assets would exceed {} MiB project limit",
                            zc_project::MAX_RETAINED_ASSET_BYTES / (1024 * 1024)
                        ));
                    } else {
                        match self.import_media_bytes_with_placement(
                            "Pasted Image.png".to_owned(),
                            "png".to_owned(),
                            AssetKind::Image,
                            bytes,
                            None,
                            place_at_playhead,
                        ) {
                            Ok(msg) | Err(msg) => self.show_toast(msg),
                        }
                    }
                }
                Err(err) => self.show_toast(err),
            }
            consumed = true;
        }

        if consumed {
            consume_dispatched_shortcut_events(ctx, &[Key::V], true);
        }
        consumed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_png_encoding_preserves_alpha() {
        let rgba = [255, 0, 0, 17, 0, 0, 255, 128, 0, 255, 0, 255, 9, 8, 7, 0];
        let image = arboard::ImageData {
            width: 2,
            height: 2,
            bytes: std::borrow::Cow::Borrowed(rgba.as_slice()),
        };
        let png = encode_clipboard_image_png(&image).expect("png");
        let decoded = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
            .expect("decode")
            .to_rgba8();
        assert_eq!(decoded.as_raw(), &rgba);
    }
}

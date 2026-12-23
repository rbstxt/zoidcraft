//! Numbered image-sequence detection, import dialog, and background APNG assembly.

use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ImageSequenceMember {
    pub(crate) path: PathBuf,
    pub(crate) number: u32,
    input_index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ImageSequenceGroup {
    prefix: String,
    members: Vec<ImageSequenceMember>,
    missing: u64,
}

impl ImageSequenceGroup {
    fn output_filename(&self) -> String {
        let stem = self.prefix.trim_end_matches([' ', '.', '_', '-']).trim();
        if stem.is_empty() {
            "Image sequence.apng".to_owned()
        } else {
            format!("{stem}.apng")
        }
    }

    fn summary(&self) -> String {
        let first = self.members.first().expect("sequence groups are nonempty");
        let last = self.members.last().expect("sequence groups are nonempty");
        let first_name = first
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("first frame");
        let last_name = last
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("last frame");
        let mut text = format!(
            "{} numbered images, {} to {}.",
            self.members.len(),
            first_name,
            last_name
        );
        if self.missing > 0 {
            text.push_str(&format!(
                " {} {} missing. The image before a gap stays visible.",
                self.missing,
                if self.missing == 1 {
                    "number is"
                } else {
                    "numbers are"
                }
            ));
        }
        text
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ImageSequenceImportState {
    paths: Vec<PathBuf>,
    groups: Vec<ImageSequenceGroup>,
    frame_rate: f64,
    place_at_playhead: bool,
    drop_target: Option<crate::ui::timeline::MediaFileDropTarget>,
}

impl ImageSequenceImportState {
    fn remaining_paths(&self) -> Vec<PathBuf> {
        let used: BTreeSet<usize> = self
            .groups
            .iter()
            .flat_map(|group| group.members.iter().map(|member| member.input_index))
            .collect();
        self.paths
            .iter()
            .enumerate()
            .filter(|(idx, _)| !used.contains(idx))
            .map(|(_, path)| path.clone())
            .collect()
    }
}

pub(crate) struct ImageSequenceImportProgress {
    completed: AtomicUsize,
    total: usize,
}

pub(crate) struct PendingImageSequenceImport {
    title: String,
    place_at_playhead: bool,
    drop_target: Option<crate::ui::timeline::MediaFileDropTarget>,
    progress: Arc<ImageSequenceImportProgress>,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Result<Vec<ImageSequenceImportOutput>, String>>,
}

struct ImageSequenceImportOutput {
    filename: String,
    bytes: Vec<u8>,
}

fn numbered_image_parts(filename: &str) -> Option<(String, u32)> {
    let lower = filename.to_ascii_lowercase();
    let extension_len = [".jpeg", ".png", ".jpg", ".webp"]
        .iter()
        .find_map(|ext| lower.ends_with(ext).then_some(ext.len()))?;
    let stem = &filename[..filename.len().saturating_sub(extension_len)];
    let digit_count = stem.bytes().rev().take_while(u8::is_ascii_digit).count();
    if digit_count == 0 || digit_count > 9 {
        return None;
    }
    let split = stem.len() - digit_count;
    let number = stem[split..].parse::<u32>().ok()?;
    Some((stem[..split].to_owned(), number))
}

/// Finds numbered PNG/JPEG/WebP sequences using Zoidium's rule: unique consecutive numbers, at least two
/// files, and at least half of the numeric span present (so dates do not become sequences).
pub(crate) fn find_image_sequence_import(
    paths: &[PathBuf],
    frame_rate: f64,
) -> Option<ImageSequenceImportState> {
    if paths.len() < 2 {
        return None;
    }
    let mut grouped: BTreeMap<(String, String), (String, Vec<ImageSequenceMember>)> =
        BTreeMap::new();
    for (input_index, path) in paths.iter().enumerate() {
        let Some(filename) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some((prefix, number)) = numbered_image_parts(filename) else {
            continue;
        };
        let parent = path
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let key = (parent, prefix.to_ascii_lowercase());
        grouped
            .entry(key)
            .or_insert_with(|| (prefix.clone(), Vec::new()))
            .1
            .push(ImageSequenceMember {
                path: path.clone(),
                number,
                input_index,
            });
    }

    let mut groups = Vec::new();
    for (_, (prefix, mut members)) in grouped {
        members.sort_by_key(|member| member.number);
        if members.len() < 2
            || members
                .windows(2)
                .any(|pair| pair[0].number == pair[1].number)
        {
            continue;
        }
        let first = u64::from(members.first()?.number);
        let last = u64::from(members.last()?.number);
        let span = last.saturating_sub(first).saturating_add(1);
        if span == 0 || (members.len() as u64).saturating_mul(2) < span {
            continue;
        }
        let member_count = members.len() as u64;
        groups.push(ImageSequenceGroup {
            prefix,
            members,
            missing: span.saturating_sub(member_count),
        });
    }
    if groups.is_empty() {
        return None;
    }
    groups.sort_by_key(ImageSequenceGroup::output_filename);
    Some(ImageSequenceImportState {
        paths: paths.to_vec(),
        groups,
        frame_rate: frame_rate.clamp(1.0, 240.0),
        place_at_playhead: true,
        drop_target: None,
    })
}

impl ZoidCraftApp {
    pub(crate) fn offer_image_sequence_import(&mut self, paths: Vec<PathBuf>) -> bool {
        self.offer_image_sequence_import_with_placement(paths, true)
    }

    pub(crate) fn offer_image_sequence_import_with_placement(
        &mut self,
        paths: Vec<PathBuf>,
        place_at_playhead: bool,
    ) -> bool {
        self.offer_image_sequence_import_with_drop_target(paths, place_at_playhead, None)
    }

    pub(crate) fn offer_image_sequence_import_with_drop_target(
        &mut self,
        paths: Vec<PathBuf>,
        place_at_playhead: bool,
        drop_target: Option<crate::ui::timeline::MediaFileDropTarget>,
    ) -> bool {
        let fps = self.session.document().fps.max(1.0);
        if let Some(mut state) = find_image_sequence_import(&paths, fps) {
            state.place_at_playhead = place_at_playhead;
            state.drop_target = drop_target;
            self.image_sequence_import = Some(state);
            true
        } else {
            false
        }
    }

    fn spawn_image_sequence_encode(&mut self, state: ImageSequenceImportState) {
        let remaining_paths = state.remaining_paths();
        if !remaining_paths.is_empty() {
            self.import_media_paths_best_effort_with_drop_target(
                remaining_paths,
                state.place_at_playhead,
                state.drop_target,
            );
        }

        let frame_rate = state.frame_rate.clamp(1.0, 240.0);
        let group_count = state.groups.len();
        let title = if group_count == 1 {
            state.groups[0].output_filename()
        } else {
            format!("{group_count} image sequences")
        };
        let state_place_at_playhead = state.place_at_playhead;
        let state_drop_target = state.drop_target;
        let encode_groups: Vec<(String, Vec<zc_render::apng::SequenceEncodeInput>)> = state
            .groups
            .into_iter()
            .map(|group| {
                (
                    group.output_filename(),
                    group
                        .members
                        .iter()
                        .map(|member| zc_render::apng::SequenceEncodeInput {
                            path: member.path.clone(),
                            number: member.number,
                        })
                        .collect(),
                )
            })
            .collect();
        let remaining_budget = usize::try_from(
            zc_project::MAX_RETAINED_ASSET_BYTES
                .saturating_sub(self.existing_embedded_asset_bytes()),
        )
        .unwrap_or(usize::MAX);
        let total_frames = encode_groups
            .iter()
            .map(|(_, inputs)| inputs.len())
            .sum::<usize>();
        let progress = Arc::new(ImageSequenceImportProgress {
            completed: AtomicUsize::new(0),
            total: total_frames,
        });
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_progress = Arc::clone(&progress);
        let worker_cancel = Arc::clone(&cancel);
        let (tx, rx) = mpsc::channel();
        let spawn_res = thread::Builder::new()
            .name("zc-image-sequence-import".to_owned())
            .spawn(move || {
                let report_progress = move |done: usize, _total: usize| {
                    worker_progress.completed.store(done, Ordering::Relaxed);
                };
                let is_cancelled = move || worker_cancel.load(Ordering::Relaxed);
                let mut outputs = Vec::with_capacity(encode_groups.len());
                let mut remaining = remaining_budget;
                let mut completed_before_group = 0usize;
                for (filename, inputs) in encode_groups {
                    let frame_base = completed_before_group;
                    let input_count = inputs.len();
                    match zc_render::apng::encode_numbered_image_sequence_with_progress(
                        &inputs,
                        frame_rate,
                        remaining,
                        |done, _| report_progress(frame_base.saturating_add(done), total_frames),
                        &is_cancelled,
                    ) {
                        Ok(bytes) => {
                            completed_before_group =
                                completed_before_group.saturating_add(input_count);
                            remaining = remaining.saturating_sub(bytes.len());
                            outputs.push(ImageSequenceImportOutput { filename, bytes });
                        }
                        Err(err) => {
                            let _ = tx.send(Err(format!("Failed to import {filename}: {err}")));
                            return;
                        }
                    }
                }
                let _ = tx.send(Ok(outputs));
            });
        match spawn_res {
            Ok(_) => {
                self.show_toast(format!("Importing {title}..."));
                self.pending_image_sequence_imports
                    .push(PendingImageSequenceImport {
                        title,
                        place_at_playhead: state_place_at_playhead,
                        drop_target: state_drop_target,
                        progress,
                        cancel,
                        rx,
                    });
            }
            Err(err) => {
                self.show_toast(format!("Failed to start image sequence import: {err}"));
            }
        }
    }

    pub(crate) fn poll_pending_image_sequence_imports(&mut self, ctx: &egui::Context) {
        if self.pending_image_sequence_imports.is_empty() {
            return;
        }
        let mut remaining = Vec::with_capacity(self.pending_image_sequence_imports.len());
        let pending = std::mem::take(&mut self.pending_image_sequence_imports);
        for item in pending {
            match item.rx.try_recv() {
                Ok(Ok(outputs)) => {
                    let count = outputs.len();
                    let mut first_error = None;
                    for output in outputs {
                        if let Err(err) = self.import_media_bytes_with_drop_target(
                            output.filename.clone(),
                            "apng".to_owned(),
                            AssetKind::Image,
                            output.bytes,
                            None,
                            item.place_at_playhead,
                            item.drop_target,
                        ) && first_error.is_none()
                        {
                            first_error = Some(err);
                        }
                    }
                    if let Some(err) = first_error {
                        self.show_toast(err);
                    } else {
                        self.show_toast(if count == 1 {
                            format!("Imported {}", item.title)
                        } else {
                            format!("Imported {count} image sequences")
                        });
                    }
                    self.force_single_render = true;
                }
                Ok(Err(err)) => self.show_toast(err),
                Err(TryRecvError::Disconnected) => {
                    self.show_toast(format!("Import failed for {}", item.title));
                }
                Err(TryRecvError::Empty) => remaining.push(item),
            }
        }
        self.pending_image_sequence_imports = remaining;
        if !self.pending_image_sequence_imports.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }

    pub(crate) fn show_image_sequence_import_progress(&mut self, ctx: &egui::Context) {
        if self.pending_image_sequence_imports.is_empty() {
            return;
        }
        let multiple = self.pending_image_sequence_imports.len() > 1;
        let pending = &mut self.pending_image_sequence_imports;
        egui::Window::new("Importing Image Sequence")
            .id(Id::unique("zc_image_sequence_import_progress"))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::new(0.0, 96.0))
            .min_width(320.0)
            .show(ctx, |ui| {
                for (idx, item) in pending.iter_mut().enumerate() {
                    ui.push_id(idx, |ui| {
                        let done = item.progress.completed.load(Ordering::Relaxed);
                        let total = item.progress.total.max(1);
                        let current = done.saturating_add(1).min(total);
                        if multiple {
                            ui.label(item.title.as_str());
                        }
                        ui.label(format!("Importing sequence {current}/{total}"));
                        ui.add(
                            egui::ProgressBar::new((done as f32 / total as f32).clamp(0.0, 1.0))
                                .desired_width(280.0),
                        );
                        if ui.button("Cancel").clicked() {
                            item.cancel.store(true, Ordering::Relaxed);
                        }
                        ui.add_space(6.0);
                    });
                }
            });
    }

    pub(crate) fn show_image_sequence_import_modal(&mut self, ctx: &egui::Context) {
        let Some(mut state) = self.image_sequence_import.take() else {
            return;
        };
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        enum Action {
            KeepOpen,
            Cancel,
            Separate,
            Sequence,
        }
        let mut action = Action::KeepOpen;
        egui::Window::new("Import Image Sequence")
            .id(Id::unique("zc_image_sequence_import"))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .min_width(420.0)
            .show(ctx, |ui| {
                for group in &state.groups {
                    ui.label(group.summary());
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("Frame rate");
                    ui.add(
                        egui::DragValue::new(&mut state.frame_rate)
                            .range(1.0..=240.0)
                            .speed(0.1)
                            .max_decimals(3)
                            .suffix(" fps"),
                    )
                    .on_hover_text("Playback rate of the imported image sequence");
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        action = Action::Cancel;
                    }
                    if ui
                        .button("Separate Images")
                        .on_hover_text("Import every numbered image as a separate still image")
                        .clicked()
                    {
                        action = Action::Separate;
                    }
                    if ui
                        .button("Import as Sequence")
                        .on_hover_text("Join the numbered image files into one animated PNG asset")
                        .clicked()
                    {
                        action = Action::Sequence;
                    }
                });
            });
        match action {
            Action::KeepOpen => self.image_sequence_import = Some(state),
            Action::Cancel => {}
            Action::Separate => self.import_media_paths_best_effort_with_drop_target(
                state.paths,
                state.place_at_playhead,
                state.drop_target,
            ),
            Action::Sequence => self.spawn_image_sequence_encode(state),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequence_detection_groups_numbered_pngs_and_ignores_sparse_numbers() {
        let paths: Vec<PathBuf> = [
            "render/frame_0001.png",
            "render/frame_0002.png",
            "render/frame_0004.png",
            "render/date_2024.png",
            "render/date_2028.png",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        let found = find_image_sequence_import(&paths, 30.0).expect("sequence");
        assert_eq!(found.groups.len(), 1);
        assert_eq!(found.groups[0].members.len(), 3);
        assert_eq!(found.groups[0].missing, 1);
        assert_eq!(found.groups[0].output_filename(), "frame.apng");
        assert_eq!(found.remaining_paths().len(), 2);
    }

    #[test]
    fn numbered_image_parser_matches_zoidium_shape() {
        assert_eq!(
            numbered_image_parts("frame_0001.png"),
            Some(("frame_".into(), 1))
        );
        assert_eq!(numbered_image_parts("123.png"), Some(("".into(), 123)));
        assert_eq!(numbered_image_parts("frame_1234567890.png"), None);
        assert_eq!(numbered_image_parts("frame_0001.apng"), None);
        assert_eq!(
            numbered_image_parts("frame_0002.jpeg"),
            Some(("frame_".into(), 2))
        );
        assert_eq!(
            numbered_image_parts("frame_0003.webp"),
            Some(("frame_".into(), 3))
        );
    }
}

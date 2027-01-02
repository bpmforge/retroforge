//! Recording a clip.

use super::*;

impl RetroForgeApp {
    /// Ticket W20-14: F10 — start recording the picture, or stop and save.
    pub(super) fn toggle_recording(&mut self, ctx: &egui::Context) {
        if self.recorder.is_some() {
            self.stop_recording(ctx, "Recording");
            return;
        }
        let size = if self.last_frame_hires {
            self.core_frame_size
        } else {
            self.last_frame_size
        };
        let (Some(_), Some((w, h))) = (&self.core, size) else {
            self.osd
                .push(crate::toast::ToastKind::Info, "Nothing to record yet", ctx);
            return;
        };
        let (Ok(w), Ok(h)) = (u32::try_from(w), u32::try_from(h)) else {
            return;
        };
        self.recorder =
            Some(crate::recording::Recorder::new(w, h, 60).with_limit(RECORDING_LIMIT_BYTES));
        self.record_started = ctx.time();
    }

    /// Ticket W20-14: stop, and encode + write on a worker thread — an
    /// APNG of a minute of frames takes seconds to encode, which must not
    /// freeze the window (FRONTEND_UI §1 principle 3).
    pub(super) fn stop_recording(&mut self, ctx: &egui::Context, why: &str) {
        let Some(recorder) = self.recorder.take() else {
            return;
        };
        let frames = recorder.frame_count();
        let dir = self.screenshots_dir();
        let name =
            crate::recording::Recorder::suggested_filename(self.position.map_or(0, |(f, _)| f));
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = match recorder.finish() {
                None => Err("nothing was captured".to_string()),
                Some(bytes) => std::fs::create_dir_all(&dir)
                    .and_then(|()| std::fs::write(dir.join(&name), bytes))
                    .map(|()| (dir.join(&name), frames))
                    .map_err(|e| e.to_string()),
            };
            let _ = tx.send(result);
        });
        self.record_done = Some(rx);
        self.osd.push_card(
            crate::toast::ToastKind::Info,
            format!("{why}: saving {frames} frames\u{2026}"),
            None,
            Some("recording"),
            ctx,
        );
    }

    /// Ticket W20-14: the REC card while recording, and the result once the
    /// worker has written the file.
    pub(super) fn poll_recording(&mut self, ctx: &egui::Context) {
        if let Some(rec) = &self.recorder {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let secs = (ctx.time() - self.record_started).max(0.0) as u64;
            let text = format!(
                "REC {}:{:02} \u{b7} {} MB",
                secs / 60,
                secs % 60,
                rec.estimated_bytes() / (1024 * 1024)
            );
            self.osd.push_card(
                crate::toast::ToastKind::Recording,
                text,
                None,
                Some("recording"),
                ctx,
            );
        }
        let Some(rx) = &self.record_done else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok((path, frames))) => {
                self.record_done = None;
                self.last_recording = Some((path.clone(), frames));
                let file = path.file_name().map_or_else(
                    || path.display().to_string(),
                    |n| n.to_string_lossy().to_string(),
                );
                self.osd.push_card(
                    crate::toast::ToastKind::Success,
                    format!("Recording saved: {file}"),
                    None,
                    Some("recording"),
                    ctx,
                );
            }
            Ok(Err(e)) => {
                self.record_done = None;
                self.osd.push_card(
                    crate::toast::ToastKind::Error,
                    format!("Recording not saved: {e}"),
                    None,
                    Some("recording"),
                    ctx,
                );
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint(),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.record_done = None,
        }
    }
}

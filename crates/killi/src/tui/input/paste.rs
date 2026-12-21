use super::super::*;

impl App {
    pub(in crate::tui) async fn paste(&mut self, text: &str) {
        if text.is_empty() {
            return self.paste_clipboard_image().await;
        }
        let Some(files) = paste::dropped_files(text) else {
            return self.editor.insert(text);
        };
        for file in files {
            match image_type(&file) {
                Some(media_type) => {
                    let name = file.file_name().map_or_else(
                        || file.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    );
                    self.attach_image(async {
                        image_url_async(&name, &file, media_type)
                            .await
                            .map(|(url, _)| url)
                    })
                    .await;
                }
                None => {
                    let shown = file.strip_prefix(&self.cwd).unwrap_or(&file);
                    self.editor.insert_word(&format!(
                        "@{}",
                        mention::escape(&shown.display().to_string())
                    ));
                }
            }
        }
    }

    pub(in crate::tui) async fn paste_clipboard_image(&mut self) {
        self.attach_image(paste::clipboard_image()).await;
    }

    async fn attach_image(&mut self, read: impl Future<Output = Result<String, String>>) {
        if !self.sees_images {
            return self.notice(&format!(
                "{} can't see images; /model switches to one that can.",
                self.status.model
            ));
        }
        if self.asking.is_some() {
            return self.notice("An answer is text only; send the image with your next message.");
        }
        match read.await {
            Ok(url) => self.editor.attach(url),
            Err(why) => self.notice(&why),
        }
    }
}

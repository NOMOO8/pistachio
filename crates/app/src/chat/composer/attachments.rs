//! Attachments: picking, pasting, loading and showing files, pictures and documents.

use super::*;

impl Composer {
    pub fn open_attach_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_picker_open(true, window, cx);
    }

    pub(super) fn set_picker_open(
        &mut self,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.picker_open == open {
            return;
        }
        self.picker_open = open;
        if open {
            // Show the cached index at once; pick up new files in the background.
            file_picker::refresh_index(&self.picker, cx);
            self.picker.update(cx, |picker, cx| {
                picker.set_selected_index(Some(IndexPath::default()), window, cx);
                picker.focus(window, cx);
            });
        } else {
            let focus = self.focus_handle(cx);
            focus.focus(window, cx);
        }
        cx.notify();
    }

    /// Called from inside the picker's own update, so it must not touch the picker.
    pub(super) fn on_pick(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        self.picker_open = false;
        let focus = self.focus_handle(cx);
        focus.focus(window, cx);
        match pick {
            // A file on the SSH host: referenced as `@path` (pi reads it there).
            Pick::File(path) if self.session.read(cx).host().is_some() => {
                let name = path.file_name().map_or_else(
                    || path.display().to_string(),
                    |name| name.to_string_lossy().into_owned(),
                );
                self.attach(Attachment {
                    order: 0,
                    path,
                    name: name.into(),
                    preview: Preview::None,
                    image: None,
                    inline: None,
                    id: None,
                });
            }
            Pick::File(path) => self.attach_paths(vec![path], cx),
            Pick::Browse => self.pick_attachments(cx),
            Pick::Dismiss => {}
        }
        cx.notify();
    }

    pub(super) fn pick_attachments(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(widgets::i18n::t("Attach").into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| this.attach_paths(paths, cx));
        })
        .detach();
    }

    /// Images and copied files on the clipboard become attachments (like pi's
    /// Ctrl+V); returns `false` to let plain text paste normally.
    pub(super) fn paste(&mut self, item: &ClipboardItem, cx: &mut Context<Self>) -> bool {
        let mut paths = Vec::new();
        let mut consumed = false;
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(image) => {
                    let mime = match image.format {
                        ImageFormat::Png => "image/png",
                        ImageFormat::Jpeg => "image/jpeg",
                        ImageFormat::Webp => "image/webp",
                        ImageFormat::Gif => "image/gif",
                        _ => continue,
                    };
                    let name = format!(
                        "pasted-image-{}.{}",
                        self.attachments.len() + 1,
                        mime.trim_start_matches("image/")
                    );
                    self.attach(Attachment {
                        order: 0,
                        path: PathBuf::from(&name),
                        name: name.into(),
                        preview: Preview::Image(Arc::new(image.clone())),
                        image: Some(ImageContent::new(
                            base64::engine::general_purpose::STANDARD.encode(&image.bytes),
                            mime,
                        )),
                        inline: None,
                        id: None,
                    });
                    consumed = true;
                }
                ClipboardEntry::ExternalPaths(external) => {
                    paths.extend(external.paths().iter().cloned());
                    consumed = true;
                }
                ClipboardEntry::String(_) => {}
            }
        }
        if !paths.is_empty() {
            self.attach_paths(paths, cx);
        }
        cx.notify();
        consumed
    }

    pub fn attach_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        // Without local file access (chat, or pi on another machine) the text of files goes along.
        let inline = !self.session.read(cx).is_local_code();
        // For how much of a text goes along.
        crate::pi::document_parsers::document_parsers(cx);
        let dir = cx.global::<AppConfig>().documents_dir.clone();
        let svg = cx.svg_renderer();
        for path in paths {
            if inline && AttachedDocument::is_one(&path) {
                self.read_document(path, cx);
                continue;
            }
            let order = self.start_loading(path.clone(), None, cx);
            let (dir, svg) = (dir.clone(), svg.clone());
            cx.spawn(async move |this, cx| {
                let attachment = cx
                    .background_executor()
                    .spawn(async move { load_attachment(path, inline, &dir, &svg) })
                    .await;
                let _ = this.update(cx, |this, cx| this.loaded(order, attachment, cx));
            })
            .detach();
        }
    }

    /// Adds `attachment` after the others.
    pub(super) fn attach(&mut self, attachment: Attachment) {
        let order = self.next_order();
        self.attachments.push(Attachment {
            order,
            ..attachment
        });
    }

    pub(super) fn next_order(&mut self) -> u64 {
        self.next_attachment += 1;
        self.next_attachment
    }

    pub(super) fn start_loading(
        &mut self,
        path: PathBuf,
        document: Option<Reading>,
        cx: &mut Context<Self>,
    ) -> u64 {
        let order = self.next_order();
        self.loading.push(Loading {
            order,
            path,
            preview: Preview::None,
            _document: document,
        });
        self.spin(cx);
        cx.notify();
        order
    }

    /// Repaints while something is being read.
    pub(super) fn spin(&mut self, cx: &mut Context<Self>) {
        if self.spinning.is_some() || cx.reduce_motion() {
            return;
        }
        self.spinning = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(spinner::FRAME).await;
                let spinning = this.update(cx, |this, cx| {
                    let reading = this.is_reading();
                    if reading {
                        cx.notify();
                    } else {
                        this.spinning = None;
                    }
                    reading
                });
                if !spinning.unwrap_or(false) {
                    break;
                }
            }
        }));
    }

    /// What is loading as `order` was read; it keeps its place.
    pub(super) fn loaded(&mut self, order: u64, attachment: Attachment, cx: &mut Context<Self>) {
        // Removed, or taken with the draft meanwhile: it is read again where it went.
        let Some(index) = self.loading.iter().position(|l| l.order == order) else {
            return;
        };
        self.loading.remove(index);
        let index = self.attachments.partition_point(|a| a.order < order);
        self.attachments.insert(
            index,
            Attachment {
                order,
                ..attachment
            },
        );
        cx.notify();
    }

    /// Reads a document for a chat with the parser in the settings.
    pub(super) fn read_document(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let (reading, stopped) = Reading::new();
        let order = self.start_loading(path.clone(), Some(reading), cx);
        let (exe, dir) = {
            let config = cx.global::<AppConfig>();
            (config.exe.clone(), config.documents_dir.clone())
        };
        // Its first page shows while it is read.
        let remembered = cx.background_executor().spawn({
            let (dir, path) = (dir.clone(), path.clone());
            async move {
                let id = attached::remember(&dir, &path);
                let preview = match &id {
                    Some(id) => remembered_preview(&dir, id),
                    None => Preview::None,
                };
                (id, preview)
            }
        });
        let (tx, rx) = async_channel::bounded(1);
        // A thread of its own: it can take minutes.
        let spawned = std::thread::Builder::new()
            .name("read-document".into())
            .spawn({
                let path = path.clone();
                move || {
                    let read = AttachedDocument::read(exe.as_ref(), &dir, &path, &stopped);
                    let _ = tx.send_blocking(read);
                }
            });
        cx.spawn(async move |this, cx| {
            let (id, preview) = remembered.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(loading) = this.loading.iter_mut().find(|l| l.order == order) {
                    loading.preview = preview.clone();
                    cx.notify();
                }
            });
            let read = match spawned {
                Ok(_) => rx.recv().await.unwrap_or_else(|e| Err(e.to_string())),
                Err(error) => Err(error.to_string()),
            };
            // What has no picture shows its start.
            let preview = match (&read, preview) {
                (Ok(document), Preview::None) => attached::start(document.text())
                    .map_or(Preview::None, |start| Preview::Text(start.into())),
                (_, preview) => preview,
            };
            let attachment = Attachment {
                order,
                name: attachment_name(&path),
                path,
                preview,
                image: None,
                inline: Some(match read {
                    Ok(document) => InlineText::Document(document),
                    Err(reason) => InlineText::Skipped(reason),
                }),
                id,
            };
            let _ = this.update(cx, |this, cx| this.loaded(order, attachment, cx));
        })
        .detach();
    }

    pub(super) fn pick_folder(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(widgets::i18n::t("Choose working folder").into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = paths.await
                && let Some(folder) = paths.pop()
            {
                let _ = this.update(cx, |this, cx| this.change_folder(folder, cx));
            }
        })
        .detach();
    }

    pub(super) fn change_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        if folder != self.session.read(cx).cwd() {
            cx.emit(ComposerEvent::ChangeFolder(folder));
        }
    }

    pub(super) fn render_attachments(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut cards: Vec<(u64, AnyElement)> = Vec::new();
        let mut room = self.room(cx);
        for attachment in &self.attachments {
            let order = attachment.order;
            let remove = cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.attachments.retain(|a| a.order != order);
                cx.notify();
            });
            let show = cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.show_attachment(order, window, cx);
            });
            let card = attachment.card(&mut room).render(remove, show, cx);
            cards.push((order, card.into_any_element()));
        }
        for loading in &self.loading {
            let order = loading.order;
            let remove = cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.loading.retain(|loading| loading.order != order);
                cx.notify();
            });
            let show = cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.show_attachment(order, window, cx);
            });
            let card = loading.card().render(remove, show, cx);
            cards.push((order, card.into_any_element()));
        }
        cards.sort_by_key(|(order, _)| *order);
        let blind = self.blind_to_pictures(cx).map(|model| {
            div()
                .px_3()
                .pt_1p5()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(widgets::i18n::tf(
                    "{} can't see pictures: it gets only the text.",
                    &[&model],
                ))
        });
        v_flex()
            .child(
                h_flex()
                    .id("attachments")
                    .flex_wrap()
                    .gap_2()
                    .px_3()
                    .pt_3()
                    .max_h(px(attachment_card::MAX_HEIGHT))
                    .overflow_y_scroll()
                    .children(cards.into_iter().map(|(_, card)| card)),
            )
            .children(blind)
    }

    /// The model's name, when a picture is attached and the model takes no pictures (pi leaves
    /// them out for it).
    pub(super) fn blind_to_pictures(&self, cx: &App) -> Option<String> {
        if !self.attachments.iter().any(|a| a.image.is_some()) {
            return None;
        }
        let model = self.session.read(cx).model()?;
        // No inputs listed: not known.
        (!model.input.is_empty() && !model.supports_images())
            .then(|| model.display_name().to_owned())
    }

    /// How much text may go along with the next message.
    pub(super) fn room(&self, cx: &App) -> Room {
        let limit = match crate::pi::document_parsers::existing(cx) {
            Some(parsers) => parsers.whole_text(),
            None => usize::try_from(documents::config::WHOLE_TEXT_BYTES).ok(),
        };
        Room::new(limit, self.session.read(cx).context_usage())
    }

    /// Shows an attached picture, PDF or text file in its viewer.
    pub(super) fn show_attachment(&self, order: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(loading) = self.loading.iter().find(|l| l.order == order) {
            pdf_viewer::open(loading.path.clone(), window, cx);
            return;
        }
        let Some(attachment) = self.attachments.iter().find(|a| a.order == order) else {
            return;
        };
        if let Some(image) = &attachment.image {
            let image = transcript::Image::new(&image.data, &image.mime_type);
            images::open_viewer(Arc::new([image]), 0, window, cx);
            return;
        }
        // Of a message that came back, only what is remembered is known.
        let dir = &cx.global::<AppConfig>().documents_dir;
        let remembered = || attached::original(dir, attachment.id.as_deref()?);
        let path = Some(attachment.path.clone())
            .filter(|path| path.is_file())
            .or_else(remembered);
        match path {
            Some(path) if attachment.is_plain() => text_viewer::open(path, window, cx),
            Some(path) => pdf_viewer::open(path, window, cx),
            None => {
                let name = &attachment.name;
                window.push_notification(
                    widgets::i18n::tf("{} is not on this computer.", &[&name.to_string()]),
                    cx,
                );
            }
        }
    }

    /// Attachments are still being read.
    pub(super) fn is_reading(&self) -> bool {
        !self.loading.is_empty()
    }
}

impl Loading {
    pub(super) fn card(&self) -> Card {
        let name = attachment_name(&self.path);
        Card {
            id: ElementId::NamedInteger("attachment".into(), self.order),
            extension: marker(&name, None),
            name,
            preview: self.preview.clone(),
            status: widgets::i18n::t("Reading…").into(),
            why: None,
            left_out: false,
            reading: true,
            can_show: is_pdf(&self.path),
        }
    }
}

impl Attachment {
    /// Its card, after others took their part of `room`.
    pub(super) fn card(&self, room: &mut Room) -> Card {
        let (remark, why) = self.remark(room);
        if let Some(InlineText::Document(document)) = &self.inline {
            room.take(document.text().len());
        }
        Card {
            id: ElementId::NamedInteger("attachment".into(), self.order),
            name: self.name.clone(),
            extension: marker(&self.name, self.image.as_ref()),
            preview: self.preview.clone(),
            status: widgets::i18n::t(&(remark.unwrap_or_else(|| self.kind()))).into(),
            why,
            left_out: matches!(self.inline, Some(InlineText::Skipped(_))),
            reading: false,
            can_show: self.image.is_some()
                || self.is_plain()
                || is_pdf(Path::new(self.name.as_ref())),
        }
    }

    /// Whether it is plain text.
    fn is_plain(&self) -> bool {
        let read = matches!(self.inline, Some(InlineText::Document(_)));
        documents::Kind::of(Path::new(self.name.as_ref())).is_none()
            && self.image.is_none()
            && (read || matches!(self.preview, Preview::Text(_)))
    }

    fn kind(&self) -> &'static str {
        if self.image.is_some() {
            "Image"
        } else if let Some(kind) = documents::Kind::of(Path::new(self.name.as_ref())) {
            kind.label()
        } else if self.is_plain() {
            "Text"
        } else {
            "File"
        }
    }

    /// What its card says besides the name and the kind of file, and why.
    pub(super) fn remark(&self, room: &Room) -> (Option<&'static str>, Option<SharedString>) {
        match &self.inline {
            Some(InlineText::Skipped(reason)) => (
                Some("Not included"),
                Some(
                    widgets::i18n::tf("It is not included: {}.", &[&reason]).into(),
                ),
            ),
            Some(InlineText::Document(document)) if document.is_cut(room) => (
                Some("Shortened"),
                Some(shortened(document.text().len()).into()),
            ),
            Some(InlineText::Document(document)) => match document.note() {
                Some(note) => (Some("Built-in reader"), Some(note.to_owned().into())),
                None => (None, None),
            },
            _ => (None, None),
        }
    }
}

/// The extension a card shows: pictures have that of their format, as once they are sent.
fn marker(name: &str, image: Option<&ImageContent>) -> Option<SharedString> {
    image
        .and_then(|image| transcript::image_extension(&image.mime_type))
        .map(SharedString::from)
        .or_else(|| prompt::extension(name).map(Into::into))
}

/// The small picture of the file that is remembered as `id`.
pub(super) fn remembered_preview(dir: &Path, id: &str) -> Preview {
    match attached::picture(dir, id) {
        Some(page) => Preview::Page(page),
        None => attached::original(dir, id)
            .as_deref()
            .map_or(Preview::None, text_preview),
    }
}

fn shortened(bytes: usize) -> String {
    let size = if bytes < 1024 * 1024 {
        format!("{} KB", bytes / 1024)
    } else {
        #[allow(clippy::cast_precision_loss)] // a size to show
        let mb = bytes as f64 / (1024. * 1024.);
        format!("{mb:.1} MB")
    };
    widgets::i18n::tf(
        "It is {} of text, so the model gets its start and the parts that match your message. \
         Settings → Document parsing says how much goes whole.",
        &[&size],
    )
}

fn is_pdf(path: &Path) -> bool {
    documents::Kind::of(path) == Some(documents::Kind::Pdf)
}

fn text_preview(path: &Path) -> Preview {
    // Some PDFs start like a text.
    if documents::Kind::of(path).is_some() {
        return Preview::None;
    }
    attached::first_lines(path).map_or(Preview::None, |lines| Preview::Text(lines.into()))
}

pub(super) fn attachment_name(path: &Path) -> SharedString {
    path.file_name()
        .map_or_else(
            || path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        )
        .into()
}

fn load_attachment(path: PathBuf, inline: bool, dir: &Path, svg: &SvgRenderer) -> Attachment {
    let name = attachment_name(&path);
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map_or_default(str::to_ascii_lowercase);
    let as_it_is = match extension.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    };
    let image = match as_it_is {
        Some(mime) => std::fs::read(&path).ok().map(|bytes| (bytes, mime)),
        // In Code sessions the source of a drawing is what matters.
        None if extension == "svg" && !inline => None,
        None => convert::to_png(&path, &extension, svg).map(|png| (png, "image/png")),
    };
    let image = image.map(|(bytes, mime)| {
        ImageContent::new(
            base64::engine::general_purpose::STANDARD.encode(bytes),
            mime,
        )
    });
    let preview = match &image {
        Some(image) => {
            images::from_base64(&image.data, &image.mime_type).map_or(Preview::None, Preview::Image)
        }
        None => text_preview(&path),
    };
    let inline = (inline && image.is_none()).then(|| match AttachedDocument::read_plain(&path) {
        Ok(text) => InlineText::Document(text),
        Err(reason) => InlineText::skipped(reason),
    });
    let id = match &inline {
        Some(InlineText::Document(_)) => attached::remember(dir, &path),
        _ => None,
    };
    Attachment {
        order: 0,
        path,
        name,
        preview,
        image,
        inline,
        id,
    }
}

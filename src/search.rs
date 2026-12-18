use eframe::egui;
use regex::{Regex, RegexBuilder};

#[derive(Default)]
pub struct Search {
    query: String,
    regex: bool,
    pattern: Option<Regex>,
    error: Option<String>,
}

impl Search {
    #[cfg(test)]
    pub fn with_regex(pattern: &str) -> Self {
        let mut search = Self {
            query: pattern.into(),
            regex: true,
            ..Default::default()
        };
        search.compile();
        search
    }
    fn compile(&mut self) {
        self.pattern = None;
        self.error = None;
        if self.query.is_empty() {
            return;
        }
        let source = if self.regex {
            self.query.clone()
        } else {
            regex::escape(&self.query)
        };
        match RegexBuilder::new(&source)
            .case_insensitive(true)
            .size_limit(2_000_000)
            .build()
        {
            Ok(re) => self.pattern = Some(re),
            Err(e) => {
                self.error = Some(
                    e.to_string()
                        .lines()
                        .last()
                        .unwrap_or("Invalid pattern")
                        .to_owned(),
                )
            }
        }
    }
    pub fn matches(&self, text: &str) -> bool {
        self.error.is_none() && self.pattern.as_ref().is_none_or(|re| re.is_match(text))
    }
    pub fn valid(&self) -> bool {
        self.error.is_none()
    }
    pub fn active(&self) -> bool {
        !self.query.is_empty()
    }
    pub fn show(&mut self, ui: &mut egui::Ui, hint: &str) -> bool {
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            let width = (ui.available_width() - 144.).max(85.);
            changed = ui
                .add(
                    egui::TextEdit::singleline(&mut self.query)
                        .desired_width(width)
                        .hint_text(hint)
                        .char_limit(512),
                )
                .changed();
            changed |= ui
                .toggle_value(&mut self.regex, "Regex")
                .on_hover_text("Case-insensitive regex, e.g. ^Last|Snow$")
                .changed();
            if ui
                .add_enabled(self.active(), egui::Button::new("Clear"))
                .clicked()
            {
                self.query.clear();
                changed = true;
            }
        });
        if changed {
            self.compile();
        }
        if let Some(error) = &self.error {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!("Invalid regex · {error}"))
                        .color(ui.visuals().error_fg_color),
                )
                .truncate(),
            )
            .on_hover_text(error);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filtered_batches_keep_hidden_checkboxes() {
        let mut desk = crate::Desk::default();
        for (name, album, checked) in [
            ("first.mp3", "Winter", true),
            ("second.mp3", "Summer", true),
            ("third.mp3", "Winter", false),
        ] {
            let mut fields = crate::Fields::default();
            fields[2] = album.into();
            desk.files.push(crate::Track {
                status: "Ready",
                path: name.into(),
                checked,
                fields,
            });
        }
        desk.library_search = Search::with_regex("^winter$");
        assert_eq!(desk.selected(), vec![std::path::PathBuf::from("first.mp3")]);
        desk.library_search = Search::with_regex("[");
        assert!(desk.selected().is_empty());
        desk.library_search = Search::default();
        assert_eq!(desk.selected().len(), 2);
    }
    #[test]
    fn search_modes_and_errors() {
        let mut s = Search {
            query: "^last|snow$".into(),
            ..Default::default()
        };
        s.compile();
        assert!(!s.matches("Last Christmas"));
        s.regex = true;
        s.compile();
        assert!(s.matches("Last Christmas") && s.matches("Let It Snow"));
        assert!(!s.matches("Snowman"));
        s.query = "[".into();
        s.compile();
        assert!(!s.matches("Anything") && !s.valid());
        s.query.clear();
        s.compile();
        assert!(s.matches("Anything"));
    }
}

use super::State;
use serde::Serialize;

#[derive(Serialize)]
pub(crate) struct WidgetSnapshot {
    home: super::home_widgets::Facts,
}

impl State {
    pub(crate) fn widget(&self) -> Option<WidgetSnapshot> {
        let owner = self.owner.as_ref()?;
        if !self.ready()
            || self.web != owner.server.web
            || self.journal.profile.as_ref()?.me.id != owner.user
        {
            return None;
        }
        Some(WidgetSnapshot {
            home: self.home_widgets(&self.events())?,
        })
    }

    pub(super) fn widget_loading(&self) -> bool {
        self.page == super::Page::Loading || self.waiting_for_recent.is_some()
    }
}

use std::sync::Arc;

use super::{TrayEntry, TrayEvent};

/// Callbacks run on the tray's own thread and must not call back into the
/// tray: the service that would answer is the one running them.
pub(super) type EventSink = Arc<dyn Fn(TrayEvent) + Send + Sync>;

pub(super) struct StatusItem {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) tooltip: String,
    pub(super) icon: ksni::Icon,
    pub(super) entries: Vec<TrayEntry>,
    pub(super) on_event: EventSink,
}

impl ksni::Tray for StatusItem {
    fn id(&self) -> String {
        self.id.clone()
    }

    fn title(&self) -> String {
        self.title.clone()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![self.icon.clone()]
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        let (title, description) = self
            .tooltip
            .split_once('\n')
            .unwrap_or((self.tooltip.as_str(), ""));
        ksni::ToolTip {
            title: title.to_owned(),
            description: description.to_owned(),
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        (self.on_event)(TrayEvent::Activated);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        self.entries.iter().map(menu_item).collect()
    }
}

fn menu_item(entry: &TrayEntry) -> ksni::MenuItem<StatusItem> {
    match *entry {
        TrayEntry::Separator => ksni::MenuItem::Separator,
        TrayEntry::Action { id, label, enabled } => ksni::menu::StandardItem {
            label: label.to_owned(),
            enabled,
            activate: Box::new(move |item: &mut StatusItem| {
                (item.on_event)(TrayEvent::Action(id));
            }),
            ..Default::default()
        }
        .into(),
    }
}

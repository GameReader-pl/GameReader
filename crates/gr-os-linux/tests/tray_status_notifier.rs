//! Drives the tray over a real session bus against a stand-in tray host.
//!
//! Needs a bus, so it is ignored by default:
//! `dbus-run-session -- cargo test -p gr-os-linux --test tray_status_notifier -- --ignored`
//!
//! To check the Flatpak sandbox policy, run the tray behind `xdg-dbus-proxy
//! --filter --talk=org.kde.StatusNotifierWatcher` and point
//! `GR_TRAY_HOST_BUS` at the unfiltered bus, where the stand-in host lives.
#![cfg(target_os = "linux")]

use std::collections::HashMap;
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;

use gr_os_linux::{LinuxTray, TrayEntry, TrayEvent, TrayImage, TraySpec};
use zbus::blocking::{connection, proxy, Connection, Proxy};
use zbus::proxy::CacheProperties;
use zbus::zvariant::{OwnedValue, Structure, Value};

struct Watcher(Sender<String>);

/// Icon name, pixmaps, title and body.
type ToolTip = (String, Vec<(i32, i32, Vec<u8>)>, String, String);

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(&self, service: &str) {
        let _ = self.0.send(service.to_owned());
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }
}

type Layout = (u32, (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>));

fn host(registrations: Sender<String>) -> zbus::Result<Connection> {
    let builder = match std::env::var("GR_TRAY_HOST_BUS") {
        Ok(address) => connection::Builder::address(address.as_str())?,
        Err(_) => connection::Builder::session()?,
    };
    builder
        .name("org.kde.StatusNotifierWatcher")?
        .serve_at("/StatusNotifierWatcher", Watcher(registrations))?
        .build()
}

/// The `(id, enabled)` of the top-level row with `label`.
fn row(menu: &Proxy<'_>, label: &str) -> (i32, bool) {
    let (_, (_, _, children)): Layout = menu
        .call("GetLayout", &(0_i32, -1_i32, Vec::<&str>::new()))
        .expect("layout");
    for child in &children {
        let row: &Structure<'_> = child.downcast_ref().expect("row structure");
        let id: i32 = row.fields()[0].downcast_ref().expect("row id");
        let properties: HashMap<String, Value<'_>> = row.fields()[1]
            .try_clone()
            .expect("properties")
            .try_into()
            .expect("property map");
        let text = properties
            .get("label")
            .and_then(|value| value.downcast_ref::<&str>().ok());
        if text == Some(label) {
            let enabled = properties
                .get("enabled")
                .and_then(|value| value.downcast_ref::<bool>().ok())
                .unwrap_or(true);
            return (id, enabled);
        }
    }
    panic!("no menu row labelled {label}");
}

#[test]
#[ignore = "needs a D-Bus session bus"]
fn publishes_the_item_and_reports_clicks_without_a_well_known_name() {
    let (registered_tx, registered_rx) = channel();
    let (events_tx, events_rx) = channel();
    let host = host(registered_tx).expect("stand-in tray host");
    let wait = Duration::from_secs(5);

    let tray = LinuxTray::spawn(
        TraySpec {
            id: "gamereader-test".to_owned(),
            title: "GameReader".to_owned(),
            icon: TrayImage {
                width: 1,
                height: 1,
                rgba: vec![10, 20, 30, 40],
            },
            entries: vec![
                TrayEntry::Action {
                    id: "stop",
                    label: "Stop",
                    enabled: false,
                },
                TrayEntry::Separator,
                TrayEntry::Action {
                    id: "quit",
                    label: "Quit",
                    enabled: true,
                },
            ],
        },
        move |event| {
            let _ = events_tx.send(event);
        },
    )
    .expect("tray");

    let service = registered_rx.recv_timeout(wait).expect("registration");
    assert!(
        service.starts_with(':'),
        "expected a unique name: {service}"
    );

    // Uncached: the protocol announces changes with its own signals, so a
    // caching proxy would keep the first values.
    let item: Proxy<'_> = proxy::Builder::new(&host)
        .destination(service.as_str())
        .and_then(|builder| builder.path("/StatusNotifierItem"))
        .and_then(|builder| builder.interface("org.kde.StatusNotifierItem"))
        .expect("item address")
        .cache_properties(CacheProperties::No)
        .build()
        .expect("item proxy");
    let pixmaps: Vec<(i32, i32, Vec<u8>)> = item.get_property("IconPixmap").expect("icon");
    assert_eq!(pixmaps, vec![(1, 1, vec![40, 10, 20, 30])]);

    let () = item.call("Activate", &(0_i32, 0_i32)).expect("activate");
    assert_eq!(events_rx.recv_timeout(wait), Ok(TrayEvent::Activated));

    let menu = Proxy::new(
        &host,
        service.as_str(),
        "/MenuBar",
        "com.canonical.dbusmenu",
    )
    .expect("menu proxy");
    assert!(!row(&menu, "Stop").1);
    tray.set_enabled("stop", true);
    let (stop, enabled) = row(&menu, "Stop");
    assert!(enabled);

    let () = menu
        .call("Event", &(stop, "clicked", Value::from(0_i32), 0_u32))
        .expect("click");
    assert_eq!(events_rx.recv_timeout(wait), Ok(TrayEvent::Action("stop")));

    tray.set_tooltip("GameReader\nPack".to_owned());
    let (_, _, title, body): ToolTip = item.get_property("ToolTip").expect("tooltip");
    assert_eq!((title.as_str(), body.as_str()), ("GameReader", "Pack"));
}

//! What only the app has of the page of an app: taking it away.

use crate::shop::Shop;
use adw::prelude::*;
use std::rc::Rc;

pub use splash_store_ui::detail::bytes;

/// Asks before an app goes.
pub fn remove(shop: &Rc<Shop>, id: &str, over: &impl IsA<gtk::Widget>) -> Option<adw::AlertDialog> {
    let (here, away) = (shop.installed(id), shop.away(id));
    let name = here.as_ref().map(|a| a.name.clone()).or(away.map(|a| a.name))?;
    let offload = here.as_ref().filter(|_| shop.can_offload(id));
    let words = match (offload, &here) {
        (Some(a), _) => format!("Offloading it frees up {}, and keeps its icon and data: press the icon to download it again.", bytes(a.size)),
        (None, Some(_)) => "You can get it again from the Store.".into(),
        (None, None) => "It is offloaded. This takes away its icon too; you can get it again from the Store.".into(),
    };
    let d = adw::AlertDialog::new(Some(&format!("Uninstall {name}?")), Some(&words));
    let forget = gtk::CheckButton::builder().label(if offload.is_some() { "When uninstalling, also move its data to the trash" } else { "Also move its settings and data to the trash" }).halign(gtk::Align::Center).build();
    if glib::home_dir().join(".var/app").join(id).is_dir() {
        d.set_extra_child(Some(&forget));
    }
    d.add_response("cancel", "_Cancel");
    if offload.is_some() {
        d.add_response("offload", "_Offload");
        let (s, id) = (shop.clone(), id.to_string());
        d.connect_response(Some("offload"), move |_, _| s.offload(&id));
    }
    d.add_response("remove", "_Uninstall");
    d.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
    d.set_default_response(Some("cancel"));
    d.set_close_response("cancel");
    let (s, id) = (shop.clone(), id.to_string());
    d.connect_response(Some("remove"), move |_, _| s.remove(&id, forget.is_active()));
    d.present(Some(over));
    Some(d)
}

//! El actualizador está en la app (`src/update.rs`): aquí queda solo lo necesario para que la
//! isla pueda pedir que la app se reinicie (al restaurar una copia de seguridad).
use std::cell::RefCell;

use crate::events::{AppEvent, EventSender};
use crate::window::tray::TrayCommand;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Offer {
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Status {
    #[default]
    Unknown,
    Ready(Offer),
}

thread_local! {
    static TO_APP: RefCell<Option<EventSender>> = const { RefCell::new(None) };
}

pub fn tell(tx: &EventSender) {
    TO_APP.set(Some(tx.clone()));
}

pub fn status() -> Status {
    Status::Unknown
}

pub fn note(_: Status) -> bool {
    false
}

pub fn install() -> Result<(), String> {
    Err(String::new())
}

pub fn ask_restart() {
    TO_APP.with_borrow(|t| {
        if let Some(tx) = t {
            tx.send(AppEvent::Run(TrayCommand::Restart));
        }
    });
}

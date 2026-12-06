// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the app can learn when the engine dies. The release profile is
//! `panic = "abort"`, so a panic ends in a wasm trap (`RuntimeError:
//! unreachable`) that says nothing. The hook here writes the panic's message
//! and place down first, and logs it to the browser console; after the trap
//! the app asks [`last_panic`] (a free function: the [`crate::Session`] is
//! not to be used again) and shows or reports that.

use std::sync::Mutex;
use std::sync::Once;

use wasm_bindgen::prelude::*;

static LAST: Mutex<Option<String>> = Mutex::new(None);
static INSTALL: Once = Once::new();

/// The longest message kept (a panic can carry a whole document's text).
const MAX_MESSAGE: usize = 4096;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console)]
    fn error(message: &str);
}

/// Record panics from here on: [`last_panic`] returns the last one. Called
/// when the module is loaded and by [`crate::Session::new`], so the app
/// needs nothing; calling it again does nothing.
#[wasm_bindgen]
pub fn install_panic_hook() {
    INSTALL.call_once(|| {
        #[cfg(not(target_arch = "wasm32"))]
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let mut message = info.to_string();
            if message.len() > MAX_MESSAGE {
                let mut end = MAX_MESSAGE;
                while !message.is_char_boundary(end) {
                    end -= 1;
                }
                message.truncate(end);
            }
            #[cfg(target_arch = "wasm32")]
            error(&format!("skriv engine panic: {message}"));
            #[cfg(not(target_arch = "wasm32"))]
            previous(info);
            // A poisoned lock is still a place to put the message.
            *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(message);
        }));
    });
}

/// The message and place of the last panic in the engine, if there was one
/// (`panicked at crates/…/lib.rs:12:5:\nmessage`). After a panic the wasm
/// instance has trapped and its sessions must be dropped: show this, reopen
/// the document from the autosave in a new instance.
#[wasm_bindgen]
pub fn last_panic() -> Option<String> {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[wasm_bindgen(start)]
fn start() {
    install_panic_hook();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_is_written_down_with_its_message_and_place() {
        install_panic_hook();
        let r = std::panic::catch_unwind(|| {
            panic!("the probe {}", 42);
        });
        assert!(r.is_err());
        let m = last_panic().unwrap();
        assert!(m.contains("panicked at") && m.contains("panics.rs"), "{m}");
        assert!(m.contains("the probe 42"), "{m}");
    }
}

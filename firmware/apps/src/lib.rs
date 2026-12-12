// SPDX-License-Identifier: Apache-2.0
//! ClearEngine runs trusted source apps without allocation.
#![no_std]
#![forbid(unsafe_code)]

pub use clearwave_sdk::{App, Event, View};
mod countdown;
mod counter;
mod stopwatch;

// Generate the menu and dispatch from the same list. State is a union
// of app sizes. The host reserves one slot per minimized tool.
macro_rules! tools {
    ($($id:ident: $ty:ty => $name:literal),+ $(,)?) => {
        pub const NAMES: &[&[u8]] = &[$($name),+];
        pub enum Running { $($id($ty)),+ }
        impl Running {
            pub fn launch(index: usize) -> Option<Self> {
                let constructors: &[fn() -> Self] = &[$(|| Self::$id(<$ty>::default())),+];
                Some(constructors.get(index)?())
            }
        }
        impl App for Running {
            fn event(&mut self, event: Event) -> bool {
                match self { $(Self::$id(app) => app.event(event)),+ }
            }
            fn alert(&self)->Option<&'static [u8]>{
                match self { $(Self::$id(app) => app.alert()),+ }
            }
            fn view(&self) -> View {
                match self { $(Self::$id(app) => app.view()),+ }
            }
        }
    };
}

tools! {
    Stopwatch: stopwatch::Stopwatch => b"Stopwatch",
    Counter: counter::Counter => b"Counter",
    Countdown: countdown::Countdown => b"Countdown",
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registry_is_bounded_and_fresh_on_launch() {
        assert!(core::mem::size_of::<Running>() <= 32);
        assert!(Running::launch(NAMES.len()).is_none());
        for i in 0..NAMES.len() {
            let mut app = Running::launch(i).unwrap();
            let start = app.view().digits;
            app.event(Event::Select);
            app.event(Event::Elapsed(1234));
            if i < 3 {
                assert_ne!(app.view().digits, start);
            }
            assert!(!app.view().caption.is_empty());
            assert_eq!(Running::launch(i).unwrap().view().digits, start);
        }
    }
}

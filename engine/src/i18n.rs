use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::cell::Cell;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    En,
    Zh,
}

thread_local! {
    static CURRENT: Cell<Lang> = const { Cell::new(Lang::En) };
}

pub fn tr<T>(zh: T, en: T) -> T {
    match CURRENT.get() {
        Lang::En => en,
        Lang::Zh => zh,
    }
}
pub fn with_lang<R>(lang: Lang, run: impl FnOnce() -> R) -> R {
    struct Scope(Lang);
    impl Drop for Scope {
        fn drop(&mut self) {
            CURRENT.set(self.0);
        }
    }
    let _restore = Scope(CURRENT.replace(lang));
    run()
}

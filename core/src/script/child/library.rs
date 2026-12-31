//! Bibliothèques embarquées, compilées une fois par processus puis rechargées en bytecode dans chaque moteur neuf.
//!
//! Pour en ajouter une : son source et sa licence dans `js/<nom>/`, et une ligne dans [`SOURCES`]. Rien d'autre ne change.

use rquickjs::module::WriteOptions;
use rquickjs::{Ctx, FromJs, Module, Result};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Avant et après un fichier CommonJS, pour en faire un module. Rien n'y change les numéros de ligne.
macro_rules! common_js {
    ($path:literal) => {
        concat!(
            // Pas de chargeur de la collection pour les dépendances internes (locales de Moment).
            "const module={exports:{}},{exports}=module,require=void 0,define=void 0;",
            include_str!($path),
            "\nexport default module.exports;"
        )
    };
}

/// Nom donné à `require`, et module dont l'export par défaut est ce que `require` rend.
const SOURCES: [(&str, &str); 11] = [
    ("ajv", include_str!("../js/ajv/bundle.js")),
    ("buffer", include_str!("../js/buffer/bundle.js")),
    ("chai", common_js!("../js/chai/chai.js")),
    ("cheerio", include_str!("../js/cheerio/bundle.js")),
    (
        "crypto-js",
        concat!(
            "export default function(random) {",
            "const globalThis={crypto:{getRandomValues(a){a[0]=random();return a}}},window=undefined,self=undefined;",
            "const module={},require=undefined;let exports={};",
            include_str!("../js/crypto-js/crypto-js.js"),
            "\nreturn module.exports;}"
        ),
    ),
    (
        "jsonwebtoken",
        concat!(
            include_str!("../js/jsonwebtoken/bridge.js"),
            include_str!("../js/jsonwebtoken/bundle.js")
        ),
    ),
    ("lodash", include_str!("../js/lodash/bundle.js")),
    ("moment", common_js!("../js/moment/moment.js")),
    ("tv4", common_js!("../js/tv4/tv4.js")),
    ("url", include_str!("../js/url/bundle.js")),
    ("xml2js", include_str!("../js/xml2js/bundle.js")),
];

pub(super) const PRELUDE: (&str, &str) = (
    "prelude",
    concat!(
        include_str!("../js/prelude.js"),
        include_str!("../js/expect.js"),
        include_str!("../js/network.js"),
        include_str!("../js/messages.js"),
        include_str!("../js/cookies.js"),
    ),
);
pub(super) const PAC: (&str, &str) = ("pac", include_str!("../js/pac.js"));

#[derive(Default)]
pub(super) struct Libraries(RefCell<HashMap<&'static str, Rc<[u8]>>>);

impl Libraries {
    /// `None` : bibliothèque inconnue.
    pub fn find<'js, T: FromJs<'js>>(&self, ctx: &Ctx<'js>, name: &str) -> Option<Result<T>> {
        let mut sources = SOURCES.iter();
        let library = sources.find(|(known, _)| *known == name)?;
        Some(self.load(ctx, *library))
    }

    pub fn load<'js, T: FromJs<'js>>(
        &self,
        ctx: &Ctx<'js>,
        (name, source): (&'static str, &'static str),
    ) -> Result<T> {
        let known = self.0.borrow().get(name).cloned();
        let bytecode = match known {
            Some(bytecode) => bytecode,
            None => {
                let options = WriteOptions {
                    strip_source: true,
                    ..WriteOptions::default()
                };
                let bytecode = Module::declare(ctx.clone(), name, source)?.write(options)?;
                let bytecode = Rc::from(bytecode);
                self.0.borrow_mut().insert(name, Rc::clone(&bytecode));
                bytecode
            }
        };
        let (module, loaded) = declared(ctx, &bytecode)?.eval()?;
        loaded.finish::<()>()?;
        module.get("default")
    }
}

/// SAFETY : ces octets viennent de `Module::write` dans ce même processus, donc de ce même QuickJS, et aucun script ne peut les toucher.
/// Ils ne sont jamais lus d'un fichier ni reçus du parent.
#[expect(
    unsafe_code,
    reason = "seule façon de charger du bytecode, cinq fois plus vite que le source"
)]
fn declared<'js>(ctx: &Ctx<'js>, bytecode: &[u8]) -> Result<Module<'js>> {
    unsafe { Module::load(ctx.clone(), bytecode) }
}

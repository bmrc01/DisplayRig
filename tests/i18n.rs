//! Keep locale changes process-local so parallel app tests always run in English.
#![cfg(windows)]

use std::{collections::BTreeMap, fs, path::Path};
use syn::{
    Expr, Lit,
    visit::{self, Visit},
};

rust_i18n::i18n!("locales", fallback = "en");
#[macro_use]
#[path = "../src/i18n.rs"]
mod i18n;

#[test]
fn live_language_switch() {
    use i18n::Language;
    Language::Portuguese.apply();
    assert_eq!(tr!("language"), "Idioma do aplicativo");
    assert_eq!(Language::System.label(), "Usar padrão do sistema");
    assert_eq!(Language::English.label(), "English");
    assert_eq!(tr!("display_count", count = 2), "2 telas");
    assert_eq!(tr!("frequency", rate = i18n::decimal(59.94)), "59,940 Hz");
    assert_eq!(tr!("apply_named", name = "Desk 1"), "Aplicar Desk 1");
    Language::English.apply();
    assert_eq!(tr!("settings"), "Settings");
    assert_eq!(Language::System.label(), "Use system setting");
    assert_eq!(Language::Portuguese.label(), "Português (Brasil)");
    assert_eq!(i18n::decimal(59.94), "59.940");
    Language::System.apply();
    assert!(matches!(&*rust_i18n::locale(), "en" | "pt-BR"));
}

fn parameters(message: &str) -> Vec<&str> {
    let mut names: Vec<_> = message
        .split("%{")
        .skip(1)
        .map(|part| part.split_once('}').unwrap().0)
        .collect();
    names.sort_unstable();
    names
}

#[test]
fn catalogs_have_matching_keys_and_parameters() {
    for dir in ["locales", "crates/fluent-gpui/locales"] {
        let load = |language: &str| -> BTreeMap<String, String> {
            serde_json::from_slice(&fs::read(format!("{dir}/{language}.json")).unwrap()).unwrap()
        };
        let en = load("en");
        let pt = load("pt-BR");
        assert_eq!(
            en.keys().collect::<Vec<_>>(),
            pt.keys().collect::<Vec<_>>(),
            "{dir}"
        );
        for (key, message) in en {
            assert!(
                !message.trim().is_empty() && !pt[&key].trim().is_empty(),
                "{dir}/{key}"
            );
            assert_eq!(parameters(&message), parameters(&pt[&key]), "{dir}/{key}");
        }
    }
}

// Check direct text arguments, leaving element IDs, keyboard bindings and icons alone.
struct UiText<'a>(&'a Path);

impl UiText<'_> {
    fn check(&self, expr: &Expr) {
        match expr {
            Expr::Lit(syn::ExprLit {
                lit: Lit::Str(value),
                ..
            }) => {
                let text = value.value();
                assert!(
                    !text.chars().any(char::is_alphabetic),
                    "{}: use tr! for UI text {text:?}",
                    self.0.display()
                );
            }
            Expr::MethodCall(call) if call.method == "into" || call.method == "to_owned" => {
                self.check(&call.receiver)
            }
            _ => {}
        }
    }
}

impl<'a> Visit<'a> for UiText<'_> {
    fn visit_expr_method_call(&mut self, call: &'a syn::ExprMethodCall) {
        let index = match call.method.to_string().as_str() {
            "child" | "label" | "aria_label" | "description" | "header" | "placeholder"
            | "set_window_title" => Some(0),
            "button" | "control_row" => Some(1),
            "state_labels" | "labels" => {
                for arg in &call.args {
                    self.check(arg);
                }
                None
            }
            _ => None,
        };
        if let Some(arg) = index.and_then(|i| call.args.get(i)) {
            self.check(arg);
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_call(&mut self, call: &'a syn::ExprCall) {
        if let Expr::Path(path) = &*call.func
            && (path.path.is_ident("section_title") || path.path.is_ident("page"))
        {
            self.check(&call.args[0]);
        }
        visit::visit_expr_call(self, call);
    }
}

#[test]
fn ui_labels_use_translations() {
    fn scan(path: &Path) {
        for entry in fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                scan(&path);
            } else if path.extension().is_some_and(|ext| ext == "rs")
                && !matches!(
                    path.file_stem().unwrap().to_str().unwrap(),
                    "tests" | "fixtures" | "fluent_integration" | "performance" | "store_preview"
                )
            {
                let file = syn::parse_file(&fs::read_to_string(&path).unwrap()).unwrap();
                UiText(&path).visit_file(&file);
            }
        }
    }
    scan(Path::new("src/app"));
}

//! The filesystem API takes paths. Its other public types must belong to those operations:
//! a returned measurement, a handle acquired by path, or a record that holds a path.
use std::collections::BTreeSet;

use syn::visit::Visit;
use syn::{FnArg, Item, Signature, Type, UseTree, Visibility};

#[derive(Default)]
struct TypeNames(BTreeSet<String>);

impl<'ast> Visit<'ast> for TypeNames {
    fn visit_type_path(&mut self, ty: &'ast syn::TypePath) {
        if let Some(segment) = ty.path.segments.last() {
            self.0.insert(segment.ident.to_string());
        }
        syn::visit::visit_type_path(self, ty);
    }
}

fn path_input(sig: &Signature) -> bool {
    sig.inputs.iter().any(|arg| {
        let FnArg::Typed(arg) = arg else { return false };
        let Type::Reference(reference) = &*arg.ty else { return false };
        matches!(&*reference.elem, Type::Path(ty) if ty.path.segments.last().is_some_and(|s| s.ident == "Path"))
    })
}

fn public(vis: &Visibility) -> bool {
    matches!(vis, Visibility::Public(_))
}

// Fail closed on other item kinds (including public modules, aliases, traits and macros).
struct NoExports;
impl<'ast> Visit<'ast> for NoExports {
    fn visit_visibility(&mut self, vis: &'ast Visibility) {
        assert!(
            !public(vis),
            "unexpected public item in the filesystem crate"
        );
    }
    fn visit_attribute(&mut self, attr: &'ast syn::Attribute) {
        assert!(
            !attr.path().is_ident("macro_export"),
            "exported filesystem macro"
        );
    }
}

#[test]
fn filesystem_exports_only_file_operations_and_their_types() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../kyubi-fs/src");
    let mut paths = Vec::new();
    super::rust_files(&root, &mut paths);
    let mut items = Vec::new();
    for path in paths {
        let file = syn::parse_file(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let module = path.file_stem().unwrap().to_str().unwrap();
        items.extend(file.items.into_iter().map(|item| (module.to_owned(), item)));
    }

    let mut file_types = TypeNames::default();
    let mut path_records = BTreeSet::new();
    let mut structs = BTreeSet::new();
    for (module, item) in &items {
        match item {
            Item::Fn(f) if public(&f.vis) => {
                assert!(path_input(&f.sig), "{} has no path argument", f.sig.ident);
                file_types.visit_return_type(&f.sig.output);
            }
            Item::Struct(s) if public(&s.vis) => {
                structs.insert((module.clone(), s.ident.to_string()));
                let mut fields = TypeNames::default();
                fields.visit_fields(&s.fields);
                if fields.0.contains("PathBuf") {
                    path_records.insert(s.ident.to_string());
                    file_types.0.insert(s.ident.to_string());
                }
            }
            Item::Impl(i) => {
                for member in &i.items {
                    if let syn::ImplItem::Fn(f) = member
                        && public(&f.vis)
                        && path_input(&f.sig)
                    {
                        file_types.visit_type(&i.self_ty);
                        file_types.visit_return_type(&f.sig.output);
                    }
                }
            }
            _ => {}
        }
    }
    for (module, name) in &structs {
        assert!(
            file_types.0.contains(name),
            "{module}::{name} is unrelated to a file operation"
        );
    }
    for (_, item) in &items {
        match item {
            Item::Fn(_) | Item::Struct(_) => {}
            Item::Impl(i) => {
                let mut owner = TypeNames::default();
                owner.visit_type(&i.self_ty);
                for member in &i.items {
                    if let syn::ImplItem::Fn(f) = member
                        && public(&f.vis)
                    {
                        assert!(
                            path_input(&f.sig)
                                || (f.sig.receiver().is_some()
                                    && !owner.0.is_disjoint(&path_records)),
                            "{} has no file path or path-bearing receiver",
                            f.sig.ident
                        );
                    } else {
                        NoExports.visit_impl_item(member);
                    }
                }
            }
            Item::Use(u) if public(&u.vis) => {
                let UseTree::Path(module) = &u.tree else {
                    panic!("expected a local file type")
                };
                let UseTree::Name(name) = &*module.tree else {
                    panic!("expected a named file type")
                };
                assert!(
                    structs.contains(&(module.ident.to_string(), name.ident.to_string())),
                    "re-export outside the file API: {}",
                    name.ident
                );
            }
            Item::Const(c) if public(&c.vis) => {
                let syn::Expr::Path(value) = &*c.expr else {
                    panic!("unrelated constant {}", c.ident)
                };
                assert!(
                    value.path.segments.len() == 2
                        && value.path.segments.first().is_some_and(|s| structs
                            .iter()
                            .any(|(_, name)| s.ident == name.as_str())),
                    "{} belongs to no file type",
                    c.ident
                );
            }
            _ => NoExports.visit_item(item),
        }
    }
}

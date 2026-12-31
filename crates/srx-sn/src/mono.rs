//! Monomorphization and closed static interface defunctionalization (`t-v02-generics`).
//!
//! Lowers generic `struct`/`enum`/`fn` declarations and `interface`/`impl` blocks into
//! concrete, zero-vtable ISO C11-ready AST items before `ir::lower_and_check`.

use crate::frontend::{
    BinOp, Diagnostic, Effect, EnumDecl, Expr, Field, FixKind, FnDecl, InterfaceDecl, ItemAttrs,
    MatchArm, Module, Param, Span, Stmt, Ty, UnOp, Variant,
};
use std::collections::{BTreeMap, BTreeSet};

const MAX_MONO_DEPTH: usize = 32;
/// Upper bound on generic `struct`/`enum`/`fn` instantiations per `monomorphize_module` call
/// (one file, or one merged package build). The depth limit alone allows exponential growth when
/// one generic body makes several calls with new type args.
const MAX_MONO_INSTANCES: usize = 4096;
/// Upper bound in bytes on the mangled name of one generic instance (the `concrete_name` of a
/// `struct`/`enum`/`fn` instance) or one builtin generic type (`mangle_ty` of
/// `Option`/`Result`/`Secret`/`Handle` that `resolve_ty` resolves). The instance budget does
/// not bound name size: `f::<Result<T, T>>` doubles the name per level. Builtin types that
/// `Some`/`Ok`/`Err`/`Handle::new` inference builds are not checked; they grow only linearly
/// with the source.
const MAX_MONO_TYPE_BYTES: usize = 1024;

fn mono_diag(code: &str, file: &str, span: Span, msg: String, fix_kind: FixKind) -> Diagnostic {
    Diagnostic {
        code: code.to_owned(),
        file: file.to_owned(),
        span,
        fn_name: String::new(),
        message: msg,
        fix_kind,
        delta: String::new(),
    }
}

fn is_builtin_generic(name: &str) -> bool {
    matches!(
        name,
        "Option" | "Result" | "Secret" | "Handle" | "Untrusted"
    )
}

fn mangle_ident(raw: &str) -> String {
    raw.replace("::", "__").replace('-', "_")
}

/// Deterministic identifier-safe mangling for a surface type.
pub fn mangle_ty(ty: &Ty) -> String {
    match ty {
        Ty::Named(n) => match n.as_str() {
            "Unit" => "unit".to_owned(),
            "Bool" => "bool".to_owned(),
            "U8" => "u8".to_owned(),
            "U16" => "u16".to_owned(),
            "U32" => "u32".to_owned(),
            "U64" => "u64".to_owned(),
            "I8" => "i8".to_owned(),
            "I16" => "i16".to_owned(),
            "I32" => "i32".to_owned(),
            "I64" => "i64".to_owned(),
            "F32" => "f32".to_owned(),
            "F64" => "f64".to_owned(),
            "Str" => "str".to_owned(),
            "Bytes" => "bytes".to_owned(),
            other => mangle_ident(other),
        },
        Ty::Generic(n, args) => {
            let arg_parts: Vec<String> = args.iter().map(mangle_ty).collect();
            match n.as_str() {
                "Option" if arg_parts.len() == 1 => format!("opt_{}", arg_parts[0]),
                "Result" if arg_parts.len() == 2 => {
                    format!("res_{}_{}", arg_parts[0], arg_parts[1])
                }
                "Secret" if arg_parts.len() == 1 => format!("secret_{}", arg_parts[0]),
                "Handle" if arg_parts.len() == 1 => format!("handle_{}", arg_parts[0]),
                "Untrusted" if arg_parts.len() == 1 => arg_parts[0].clone(),
                other => format!("{}__{}", mangle_ident(other), arg_parts.join("__")),
            }
        }
        Ty::Array(inner, len) => format!("arr_{}_{len}", mangle_ty(inner)),
        Ty::ArrayParam(inner, param) => format!("arr_{}_{param}", mangle_ty(inner)),
        Ty::ConstInt(n) => n.to_string(),
        Ty::Ref { is_mut, inner } => {
            if *is_mut {
                format!("ref_mut_{}", mangle_ty(inner))
            } else {
                format!("ref_{}", mangle_ty(inner))
            }
        }
    }
}

fn variant_label_for_ty(ty: &Ty) -> String {
    match ty {
        Ty::Named(n) => mangle_ident(n),
        other => mangle_ty(other),
    }
}

fn ty_has_user_generic(ty: &Ty) -> bool {
    match ty {
        Ty::Named(_) => false,
        Ty::Generic(n, args) => !is_builtin_generic(n) || args.iter().any(ty_has_user_generic),
        Ty::Array(inner, _) | Ty::Ref { inner, .. } => ty_has_user_generic(inner),
        Ty::ArrayParam(_, _) | Ty::ConstInt(_) => true,
    }
}

fn expr_has_generics(expr: &Expr) -> bool {
    match expr {
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) | Expr::Ident(_, _) => false,
        Expr::Call {
            type_args, args, ..
        } => !type_args.is_empty() || args.iter().any(expr_has_generics),
        Expr::MethodCall { receiver, args, .. } => {
            expr_has_generics(receiver) || args.iter().any(expr_has_generics)
        }
        Expr::Field { target, .. } => expr_has_generics(target),
        Expr::Index { target, index, .. } => expr_has_generics(target) || expr_has_generics(index),
        Expr::ArrayLit(elems, _) => elems.iter().any(expr_has_generics),
        Expr::ArrayRepeat {
            value, len_param, ..
        } => len_param.is_some() || expr_has_generics(value),
        Expr::StructLit {
            type_args, fields, ..
        } => !type_args.is_empty() || fields.iter().any(|(_, v)| expr_has_generics(v)),
        Expr::Bin { lhs, rhs, .. } => expr_has_generics(lhs) || expr_has_generics(rhs),
        Expr::Unary { expr: inner, .. }
        | Expr::Borrow { target: inner, .. }
        | Expr::Try(inner, _) => expr_has_generics(inner),
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            expr_has_generics(cond)
                || stmts_have_generics(then_body)
                || stmts_have_generics(else_body)
        }
        Expr::Loop { body, .. } => stmts_have_generics(body),
        Expr::Match {
            scrutinee, arms, ..
        } => expr_has_generics(scrutinee) || arms.iter().any(|a| expr_has_generics(&a.expr)),
    }
}

fn stmts_have_generics(stmts: &[Stmt]) -> bool {
    for st in stmts {
        match st {
            Stmt::Let { ty, value, .. } => {
                if ty.as_ref().is_some_and(ty_has_user_generic) || expr_has_generics(value) {
                    return true;
                }
            }
            Stmt::Assign { value, .. } => {
                if expr_has_generics(value) {
                    return true;
                }
            }
            Stmt::IndexAssign { index, value, .. } => {
                if expr_has_generics(index) || expr_has_generics(value) {
                    return true;
                }
            }
            Stmt::While { cond, body, .. } => {
                if expr_has_generics(cond) || stmts_have_generics(body) {
                    return true;
                }
            }
            Stmt::ForRange {
                start, end, body, ..
            } => {
                if expr_has_generics(start) || expr_has_generics(end) || stmts_have_generics(body) {
                    return true;
                }
            }
            Stmt::Return { value, .. } => {
                if value.as_ref().is_some_and(expr_has_generics) {
                    return true;
                }
            }
            Stmt::Break(_) | Stmt::Continue(_) => {}
            Stmt::Expr(e) => {
                if expr_has_generics(e) {
                    return true;
                }
            }
        }
    }
    false
}

pub(crate) fn needs_monomorphization(m: &Module) -> bool {
    if !m.interfaces.is_empty() || !m.impls.is_empty() {
        return true;
    }
    if m.structs
        .iter()
        .any(|s| !s.type_params.is_empty() || s.fields.iter().any(|f| ty_has_user_generic(&f.ty)))
    {
        return true;
    }
    if m.enums.iter().any(|e| {
        !e.type_params.is_empty()
            || e.variants
                .iter()
                .any(|v| v.payload.as_ref().is_some_and(ty_has_user_generic))
    }) {
        return true;
    }
    if m.consts
        .iter()
        .any(|c| ty_has_user_generic(&c.ty) || expr_has_generics(&c.value))
    {
        return true;
    }
    if m.externs.iter().any(|ex| {
        ty_has_user_generic(&ex.ret_ty) || ex.params.iter().any(|p| ty_has_user_generic(&p.ty))
    }) {
        return true;
    }
    m.functions.iter().any(|f| {
        !f.type_params.is_empty()
            || ty_has_user_generic(&f.ret_ty)
            || f.params.iter().any(|p| ty_has_user_generic(&p.ty))
            || f.contracts.iter().any(|c| {
                expr_has_generics(&c.expr) || c.fallback.as_ref().is_some_and(expr_has_generics)
            })
            || stmts_have_generics(&f.body)
    })
}

fn subst_ty(ty: &Ty, subst: &BTreeMap<String, Ty>) -> Ty {
    match ty {
        Ty::Named(n) => subst.get(n).cloned().unwrap_or_else(|| ty.clone()),
        Ty::Generic(n, args) => {
            if args.is_empty()
                && let Some(rep) = subst.get(n)
            {
                return rep.clone();
            }
            Ty::Generic(n.clone(), args.iter().map(|a| subst_ty(a, subst)).collect())
        }
        Ty::Array(inner, len) => Ty::Array(Box::new(subst_ty(inner, subst)), *len),
        Ty::ArrayParam(inner, param) => {
            let inner_sub = Box::new(subst_ty(inner, subst));
            if let Some(Ty::ConstInt(n)) = subst.get(param) {
                Ty::Array(inner_sub, *n)
            } else {
                Ty::ArrayParam(inner_sub, param.clone())
            }
        }
        Ty::ConstInt(n) => Ty::ConstInt(*n),
        Ty::Ref { is_mut, inner } => Ty::Ref {
            is_mut: *is_mut,
            inner: Box::new(subst_ty(inner, subst)),
        },
    }
}

fn effects_subset(sub: &[Effect], sup: &[Effect]) -> bool {
    sub.iter().all(|e| sup.contains(e))
}

#[derive(Clone, Debug)]
struct ImplInfo {
    target_ty: Ty,
    variant_name: String,
    methods: BTreeMap<String, String>,
}

struct MonoCtx<'a> {
    file: &'a str,
    generic_structs: BTreeMap<String, &'a crate::frontend::StructDecl>,
    generic_enums: BTreeMap<String, &'a EnumDecl>,
    generic_fns: BTreeMap<String, &'a FnDecl>,
    interfaces: BTreeMap<String, &'a InterfaceDecl>,
    /// `iface_name -> (mangled_target_ty -> ImplInfo)`
    impls_by_iface: BTreeMap<String, BTreeMap<String, ImplInfo>>,
    /// `concrete_struct_name -> (orig_template_name, concrete_args)`
    struct_origins: BTreeMap<String, (String, Vec<Ty>)>,
    /// `concrete_enum_name -> (orig_template_name, concrete_args)`
    enum_origins: BTreeMap<String, (String, Vec<Ty>)>,
    /// `concrete_enum_name -> (orig_variant_name -> mangled_variant_name)`
    enum_variants: BTreeMap<String, BTreeMap<String, String>>,
    /// `concrete_struct_name -> (field_name -> concrete_field_ty)`
    concrete_struct_fields: BTreeMap<String, BTreeMap<String, Ty>>,
    /// `concrete_fn_name -> (param_tys, ret_ty)`
    concrete_fn_sigs: BTreeMap<String, (Vec<Ty>, Ty)>,
    /// `concrete_const_name -> concrete_ty`
    concrete_const_tys: BTreeMap<String, Ty>,
    /// `concrete_enum_name -> (mangled_variant_name -> Option<payload_ty>)`
    concrete_enum_payloads: BTreeMap<String, BTreeMap<String, Option<Ty>>>,
    done_structs: BTreeMap<(String, String), String>,
    done_enums: BTreeMap<(String, String), String>,
    done_fns: BTreeMap<(String, String), String>,
    out_structs: Vec<crate::frontend::StructDecl>,
    out_enums: Vec<EnumDecl>,
    out_fns: Vec<FnDecl>,
    fn_queue: Vec<(FnDecl, BTreeMap<String, Ty>, usize)>,
    /// Count of generic instantiations created so far (structs, enums, and fns).
    instance_count: usize,
    /// Set after `GEN_MONO_BUDGET` or `GEN_MONO_TYPE_SIZE`; stops all new instantiation.
    halted: bool,
    /// Set after the first `GEN_MONO_DEPTH`; later depth overflows stay silent.
    depth_reported: bool,
    errs: Vec<Diagnostic>,
}

impl<'a> MonoCtx<'a> {
    fn check_bound(&mut self, iface: &str, arg_ty: &Ty, span: Span) -> bool {
        let m_arg = mangle_ty(arg_ty);
        if let Some(map) = self.impls_by_iface.get(iface)
            && map.contains_key(&m_arg)
        {
            return true;
        }
        self.errs.push(mono_diag(
            crate::catalog::DIAG_GEN_BOUND_UNSAT,
            self.file,
            span,
            format!("Type '{}' does not implement interface '{iface}'.", arg_ty),
            FixKind::SignatureWidening,
        ));
        false
    }

    fn validate_type_args(
        &mut self,
        item_name: &str,
        params: &[crate::frontend::TypeParam],
        args: &[Ty],
        span: Span,
    ) -> bool {
        if args.len() != params.len() {
            self.errs.push(mono_diag(
                crate::catalog::DIAG_GEN_ARITY,
                self.file,
                span,
                format!(
                    "Generic item '{item_name}' expects {} arg(s), found {}.",
                    params.len(),
                    args.len()
                ),
                FixKind::Mechanical,
            ));
            return false;
        }
        let mut ok = true;
        for (tp, arg) in params.iter().zip(args.iter()) {
            if tp.is_const {
                if !matches!(arg, Ty::ConstInt(_)) {
                    self.errs.push(mono_diag(
                        crate::catalog::DIAG_GEN_CONST_ARG,
                        self.file,
                        span,
                        format!(
                            "Const generic parameter '{}' of '{item_name}' expects an integer literal, found '{arg}'.",
                            tp.name
                        ),
                        FixKind::Mechanical,
                    ));
                    ok = false;
                }
            } else if matches!(arg, Ty::ConstInt(_)) {
                self.errs.push(mono_diag(
                    crate::catalog::DIAG_GEN_CONST_ARG,
                    self.file,
                    span,
                    format!(
                        "Type parameter '{}' of '{item_name}' expects a type, found integer constant '{arg}'.",
                        tp.name
                    ),
                    FixKind::Mechanical,
                ));
                ok = false;
            } else if let Some(bound) = &tp.bound {
                let _ = self.check_bound(bound, arg, span);
            }
        }
        ok
    }

    /// Reports `GEN_MONO_DEPTH` for the first overflow in this module only.
    fn report_depth_once(&mut self, span: Span, subject: impl FnOnce() -> String) {
        if self.depth_reported {
            return;
        }
        self.depth_reported = true;
        self.errs.push(mono_diag(
            crate::catalog::DIAG_GEN_MONO_DEPTH,
            self.file,
            span,
            format!(
                "Monomorphization depth exceeded {MAX_MONO_DEPTH} on {}.",
                subject()
            ),
            FixKind::SplitRequired,
        ));
    }

    /// Reserves one slot in the instance budget. Reports `GEN_MONO_BUDGET` once and returns
    /// `false` when the budget is spent or a size overflow halted new instantiation.
    fn reserve_instance(&mut self, kind: &str, name: &str, span: Span) -> bool {
        if self.halted {
            return false;
        }
        if self.instance_count < MAX_MONO_INSTANCES {
            self.instance_count += 1;
            return true;
        }
        self.halted = true;
        self.errs.push(mono_diag(
            crate::catalog::DIAG_GEN_MONO_BUDGET,
            self.file,
            span,
            format!(
                "Monomorphization needs more than {MAX_MONO_INSTANCES} generic instances at {kind} '{name}'."
            ),
            FixKind::SplitRequired,
        ));
        false
    }

    /// Checks the length of the mangled name of a generic instance or builtin generic type.
    /// Returns `false` when `mangled` is longer than `MAX_MONO_TYPE_BYTES`. If no limit halted
    /// new instantiation yet, it also reports `GEN_MONO_TYPE_SIZE` and halts it. After
    /// `GEN_MONO_BUDGET`, it reports nothing.
    fn mangled_name_fits(&mut self, generic: &str, mangled: &str, span: Span) -> bool {
        if mangled.len() <= MAX_MONO_TYPE_BYTES {
            return true;
        }
        if !self.halted {
            self.halted = true;
            self.errs.push(mono_diag(
                crate::catalog::DIAG_GEN_MONO_TYPE_SIZE,
                self.file,
                span,
                format!(
                    "Instance of generic '{generic}' has a mangled name of {} bytes, longer than {MAX_MONO_TYPE_BYTES}.",
                    mangled.len()
                ),
                FixKind::SplitRequired,
            ));
        }
        false
    }

    fn resolve_ty(&mut self, ty: &Ty, span: Span, depth: usize) -> Ty {
        if depth > MAX_MONO_DEPTH {
            self.report_depth_once(span, || format!("type '{ty}'"));
            return ty.clone();
        }
        match ty {
            Ty::Named(_) => ty.clone(),
            Ty::ConstInt(n) => Ty::ConstInt(*n),
            Ty::Array(inner, len) => Ty::Array(Box::new(self.resolve_ty(inner, span, depth)), *len),
            Ty::ArrayParam(inner, param) => {
                self.errs.push(mono_diag(
                    crate::catalog::DIAG_GEN_CONST_ARG,
                    self.file,
                    span,
                    format!(
                        "Unresolved const generic parameter '{param}' in array length. Hint: declare '<const {param}: U32>' on the fn/struct or use a concrete integer length like '[U8; 32]'."
                    ),
                    FixKind::Mechanical,
                ));
                Ty::Array(Box::new(self.resolve_ty(inner, span, depth)), 0)
            }
            Ty::Ref { is_mut, inner } => Ty::Ref {
                is_mut: *is_mut,
                inner: Box::new(self.resolve_ty(inner, span, depth)),
            },
            Ty::Generic(name, args) => {
                let resolved_args: Vec<Ty> = args
                    .iter()
                    .map(|a| self.resolve_ty(a, span, depth + 1))
                    .collect();
                if is_builtin_generic(name) {
                    let resolved = Ty::Generic(name.clone(), resolved_args);
                    if !self.mangled_name_fits(name, &mangle_ty(&resolved), span) {
                        return ty.clone();
                    }
                    return resolved;
                }
                if let Some(s_decl) = self.generic_structs.get(name).copied() {
                    if !self.validate_type_args(name, &s_decl.type_params, &resolved_args, span) {
                        return ty.clone();
                    }
                    let concrete = self.instantiate_struct(s_decl, &resolved_args, span, depth + 1);
                    return Ty::Named(concrete);
                }
                if let Some(e_decl) = self.generic_enums.get(name).copied() {
                    if !self.validate_type_args(name, &e_decl.type_params, &resolved_args, span) {
                        return ty.clone();
                    }
                    let concrete = self.instantiate_enum(e_decl, &resolved_args, span, depth + 1);
                    return Ty::Named(concrete);
                }
                let hint = crate::guide::suggest_non_generic_type_hint(name)
                    .or_else(|| crate::guide::suggest_unknown_type_hint(name));
                let msg = match hint {
                    Some(h) => format!("Unknown generic type '{name}'. {h}"),
                    None => format!("Unknown generic type '{name}'."),
                };
                self.errs.push(mono_diag(
                    crate::catalog::DIAG_GEN_UNRESOLVED_TYPE,
                    self.file,
                    span,
                    msg,
                    FixKind::Mechanical,
                ));
                ty.clone()
            }
        }
    }

    fn instantiate_struct(
        &mut self,
        s_decl: &'a crate::frontend::StructDecl,
        args: &[Ty],
        span: Span,
        depth: usize,
    ) -> String {
        if depth > MAX_MONO_DEPTH {
            self.report_depth_once(span, || format!("struct '{}'", s_decl.name));
            return s_decl.name.clone();
        }
        let arg_key = args.iter().map(mangle_ty).collect::<Vec<_>>().join("__");
        let map_key = (s_decl.name.clone(), arg_key.clone());
        if let Some(existing) = self.done_structs.get(&map_key) {
            return existing.clone();
        }
        let concrete_name = format!("{}__{arg_key}", mangle_ident(&s_decl.name));
        if !self.mangled_name_fits(&s_decl.name, &concrete_name, span)
            || !self.reserve_instance("struct", &s_decl.name, span)
        {
            return concrete_name;
        }
        self.done_structs.insert(map_key, concrete_name.clone());
        self.struct_origins
            .insert(concrete_name.clone(), (s_decl.name.clone(), args.to_vec()));

        let mut subst = BTreeMap::new();
        for (tp, arg) in s_decl.type_params.iter().zip(args.iter()) {
            subst.insert(tp.name.clone(), arg.clone());
        }
        let mut fields = Vec::with_capacity(s_decl.fields.len());
        let mut field_map = BTreeMap::new();
        for f in &s_decl.fields {
            let fty = self.resolve_ty(&subst_ty(&f.ty, &subst), span, depth + 1);
            field_map.insert(f.name.clone(), fty.clone());
            fields.push(Field {
                name: f.name.clone(),
                ty: fty,
            });
        }
        self.concrete_struct_fields
            .insert(concrete_name.clone(), field_map);
        self.out_structs.push(crate::frontend::StructDecl {
            is_pub: s_decl.is_pub,
            name: concrete_name.clone(),
            type_params: Vec::new(),
            fields,
            span: s_decl.span,
        });
        concrete_name
    }

    fn instantiate_enum(
        &mut self,
        e_decl: &'a EnumDecl,
        args: &[Ty],
        span: Span,
        depth: usize,
    ) -> String {
        if depth > MAX_MONO_DEPTH {
            self.report_depth_once(span, || format!("enum '{}'", e_decl.name));
            return e_decl.name.clone();
        }
        let arg_key = args.iter().map(mangle_ty).collect::<Vec<_>>().join("__");
        let map_key = (e_decl.name.clone(), arg_key.clone());
        if let Some(existing) = self.done_enums.get(&map_key) {
            return existing.clone();
        }
        let concrete_name = format!("{}__{arg_key}", mangle_ident(&e_decl.name));
        if !self.mangled_name_fits(&e_decl.name, &concrete_name, span)
            || !self.reserve_instance("enum", &e_decl.name, span)
        {
            return concrete_name;
        }
        self.done_enums.insert(map_key, concrete_name.clone());
        self.enum_origins
            .insert(concrete_name.clone(), (e_decl.name.clone(), args.to_vec()));

        let mut subst = BTreeMap::new();
        for (tp, arg) in e_decl.type_params.iter().zip(args.iter()) {
            subst.insert(tp.name.clone(), arg.clone());
        }
        let mut variants = Vec::with_capacity(e_decl.variants.len());
        let mut vmap = BTreeMap::new();
        let mut payload_map = BTreeMap::new();
        for v in &e_decl.variants {
            let vm = format!("{concrete_name}__{}", v.name);
            let payload = v
                .payload
                .as_ref()
                .map(|p| self.resolve_ty(&subst_ty(p, &subst), span, depth + 1));
            vmap.insert(v.name.clone(), vm.clone());
            payload_map.insert(vm.clone(), payload.clone());
            variants.push(Variant { name: vm, payload });
        }
        self.enum_variants.insert(concrete_name.clone(), vmap);
        self.concrete_enum_payloads
            .insert(concrete_name.clone(), payload_map);
        self.out_enums.push(EnumDecl {
            is_pub: e_decl.is_pub,
            name: concrete_name.clone(),
            type_params: Vec::new(),
            variants,
            span: e_decl.span,
        });
        concrete_name
    }

    fn instantiate_fn(
        &mut self,
        f_decl: &'a FnDecl,
        args: &[Ty],
        span: Span,
        depth: usize,
    ) -> String {
        if depth > MAX_MONO_DEPTH {
            self.report_depth_once(span, || format!("function '{}'", f_decl.name));
            return f_decl.name.clone();
        }
        let arg_key = args.iter().map(mangle_ty).collect::<Vec<_>>().join("__");
        let map_key = (f_decl.name.clone(), arg_key.clone());
        if let Some(existing) = self.done_fns.get(&map_key) {
            return existing.clone();
        }
        if !self.validate_type_args(&f_decl.name, &f_decl.type_params, args, span) {
            return f_decl.name.clone();
        }
        let concrete_name = format!("{}__{arg_key}", mangle_ident(&f_decl.name));
        if !self.mangled_name_fits(&f_decl.name, &concrete_name, span)
            || !self.reserve_instance("function", &f_decl.name, span)
        {
            return concrete_name;
        }
        self.done_fns.insert(map_key, concrete_name.clone());

        let mut subst = BTreeMap::new();
        for (tp, arg) in f_decl.type_params.iter().zip(args.iter()) {
            subst.insert(tp.name.clone(), arg.clone());
        }
        let mut cloned = f_decl.clone();
        cloned.name = concrete_name.clone();
        cloned.type_params.clear();
        cloned.is_pub = false;
        let mut ptys = Vec::with_capacity(cloned.params.len());
        for p in &mut cloned.params {
            p.ty = self.resolve_ty(&subst_ty(&p.ty, &subst), span, depth + 1);
            ptys.push(p.ty.clone());
        }
        cloned.ret_ty = self.resolve_ty(&subst_ty(&cloned.ret_ty, &subst), span, depth + 1);
        self.concrete_fn_sigs
            .insert(concrete_name.clone(), (ptys, cloned.ret_ty.clone()));
        self.fn_queue.push((cloned, subst, depth + 1));
        concrete_name
    }

    fn unify_ty_pattern(
        &self,
        pat: &Ty,
        actual: &Ty,
        bindings: &mut BTreeMap<String, Ty>,
        tparams: &BTreeSet<String>,
    ) {
        match (pat, actual) {
            (Ty::Named(p), act) if tparams.contains(p) => {
                bindings.entry(p.clone()).or_insert_with(|| act.clone());
            }
            (Ty::Array(pi, _), Ty::Array(ai, _)) => {
                self.unify_ty_pattern(pi, ai, bindings, tparams);
            }
            (Ty::ArrayParam(pi, pname), Ty::Array(ai, alen)) => {
                self.unify_ty_pattern(pi, ai, bindings, tparams);
                if tparams.contains(pname) {
                    bindings
                        .entry(pname.clone())
                        .or_insert_with(|| Ty::ConstInt(*alen));
                }
            }
            (Ty::ConstInt(_), Ty::ConstInt(_)) => {}
            (Ty::Ref { inner: pi, .. }, Ty::Ref { inner: ai, .. }) => {
                self.unify_ty_pattern(pi, ai, bindings, tparams);
            }
            (Ty::Generic(pn, pargs), Ty::Generic(an, aargs))
                if pn == an && pargs.len() == aargs.len() =>
            {
                for (pa, aa) in pargs.iter().zip(aargs.iter()) {
                    self.unify_ty_pattern(pa, aa, bindings, tparams);
                }
            }
            (Ty::Generic(pn, pargs), Ty::Named(an)) => {
                if let Some((orig, orig_args)) = self.struct_origins.get(an)
                    && orig == pn
                    && orig_args.len() == pargs.len()
                {
                    for (pa, aa) in pargs.iter().zip(orig_args.iter()) {
                        self.unify_ty_pattern(pa, aa, bindings, tparams);
                    }
                } else if let Some((orig, orig_args)) = self.enum_origins.get(an)
                    && orig == pn
                    && orig_args.len() == pargs.len()
                {
                    for (pa, aa) in pargs.iter().zip(orig_args.iter()) {
                        self.unify_ty_pattern(pa, aa, bindings, tparams);
                    }
                }
            }
            _ => {}
        }
    }

    /// The `self` argument of a method call. `callee` can take `self` by
    /// reference, and then a value receiver is borrowed.
    fn self_arg(&self, callee: &str, receiver: &Expr, recv_ty: &Ty) -> Expr {
        match self
            .concrete_fn_sigs
            .get(callee)
            .and_then(|(p, _)| p.first())
        {
            Some(Ty::Ref { is_mut, .. }) if !matches!(recv_ty, Ty::Ref { .. }) => Expr::Borrow {
                is_mut: *is_mut,
                target: Box::new(receiver.clone()),
                span: receiver.span(),
            },
            _ => receiver.clone(),
        }
    }

    fn lookup_impl_for_method(&self, receiver_ty: &Ty, method: &str) -> Option<(String, String)> {
        let m_ty = mangle_ty(receiver_ty);
        for (iface_name, impl_map) in &self.impls_by_iface {
            if let Some(info) = impl_map.get(&m_ty)
                && let Some(fn_name) = info.methods.get(method)
            {
                return Some((iface_name.clone(), fn_name.clone()));
            }
        }
        None
    }

    fn rewrite_stmts(
        &mut self,
        stmts: &mut [Stmt],
        subst: &BTreeMap<String, Ty>,
        scopes: &mut Vec<BTreeMap<String, Ty>>,
        ret_ty: &Ty,
        depth: usize,
    ) {
        let last_idx = stmts.len().saturating_sub(1);
        for (i, st) in stmts.iter_mut().enumerate() {
            let is_tail = i == last_idx;
            match st {
                Stmt::Let {
                    name,
                    ty,
                    value,
                    span,
                } => {
                    let expected = ty
                        .as_ref()
                        .map(|t| self.resolve_ty(&subst_ty(t, subst), *span, depth));
                    if let Some(ref exp) = expected {
                        *ty = Some(exp.clone());
                    }
                    let val_ty = self.rewrite_expr(value, subst, scopes, expected.as_ref(), depth);
                    let final_ty = expected.unwrap_or(val_ty);
                    if let Some(sc) = scopes.last_mut() {
                        sc.insert(name.clone(), final_ty);
                    }
                }
                Stmt::Assign {
                    name,
                    fields,
                    value,
                    ..
                } => {
                    let exp = lookup_scope_ty(scopes, name).map(|mut t| {
                        for f in fields.iter() {
                            t = self.resolve_field_ty(&t, f);
                        }
                        t
                    });
                    let _ = self.rewrite_expr(value, subst, scopes, exp.as_ref(), depth);
                }
                Stmt::IndexAssign { index, value, .. } => {
                    let _ = self.rewrite_expr(index, subst, scopes, None, depth);
                    let _ = self.rewrite_expr(value, subst, scopes, None, depth);
                }
                Stmt::While { cond, body, .. } => {
                    let _ = self.rewrite_expr(cond, subst, scopes, None, depth);
                    scopes.push(BTreeMap::new());
                    self.rewrite_stmts(body, subst, scopes, &Ty::Named("Unit".to_owned()), depth);
                    scopes.pop();
                }
                Stmt::ForRange {
                    var,
                    start,
                    end,
                    body,
                    ..
                } => {
                    let st_ty = self.rewrite_expr(start, subst, scopes, None, depth);
                    let en_ty = self.rewrite_expr(end, subst, scopes, None, depth);
                    // A typed bound gives the type of the variable.
                    let lit = crate::backend_common::is_int_literal_expr;
                    let loop_ty = match (lit(start), lit(end)) {
                        (true, false) => en_ty,
                        (false, true) => st_ty,
                        _ if st_ty == en_ty && !lit(start) => st_ty,
                        _ if matches!(st_ty, Ty::Named(ref n) if n.starts_with('I'))
                            || matches!(en_ty, Ty::Named(ref n) if n.starts_with('I')) =>
                        {
                            Ty::Named("I64".to_owned())
                        }
                        _ => Ty::Named("U64".to_owned()),
                    };
                    let mut sc = BTreeMap::new();
                    sc.insert(var.clone(), loop_ty);
                    scopes.push(sc);
                    self.rewrite_stmts(body, subst, scopes, &Ty::Named("Unit".to_owned()), depth);
                    scopes.pop();
                }
                Stmt::Return { value, .. } => {
                    if let Some(v) = value {
                        let exp = if matches!(ret_ty, Ty::Named(n) if n == "Unit") {
                            None
                        } else {
                            Some(ret_ty)
                        };
                        let _ = self.rewrite_expr(v, subst, scopes, exp, depth);
                    }
                }
                Stmt::Break(_) | Stmt::Continue(_) => {}
                Stmt::Expr(e) => {
                    let exp = if is_tail && !matches!(ret_ty, Ty::Named(n) if n == "Unit") {
                        Some(ret_ty)
                    } else {
                        None
                    };
                    let _ = self.rewrite_expr(e, subst, scopes, exp, depth);
                }
            }
        }
    }

    fn resolve_field_ty(&self, tgt: &Ty, field: &str) -> Ty {
        match tgt {
            Ty::Ref { inner, .. } => self.resolve_field_ty(inner, field),
            Ty::Named(n) => self
                .concrete_struct_fields
                .get(n)
                .and_then(|fm| fm.get(field))
                .cloned()
                .unwrap_or_else(|| match field {
                    "len" => Ty::Named("U32".to_owned()),
                    _ => Ty::Named("U64".to_owned()),
                }),
            _ => Ty::Named("U64".to_owned()),
        }
    }

    fn rewrite_expr(
        &mut self,
        expr: &mut Expr,
        subst: &BTreeMap<String, Ty>,
        scopes: &mut Vec<BTreeMap<String, Ty>>,
        expected: Option<&Ty>,
        depth: usize,
    ) -> Ty {
        if let Expr::Ident(n, span) = expr
            && let Some(Ty::ConstInt(val)) = subst.get(n.as_str())
        {
            let sp = *span;
            let num = u64::try_from(*val).unwrap_or(0);
            *expr = Expr::Int(num, sp);
            return expected
                .filter(|t| {
                    matches!(
                        t,
                        Ty::Named(tn)
                            if matches!(
                                tn.as_str(),
                                "U8" | "U16" | "U32" | "U64" | "I8" | "I16" | "I32" | "I64"
                            )
                    )
                })
                .cloned()
                .unwrap_or_else(|| Ty::Named("U32".to_owned()));
        }
        match expr {
            Expr::Int(_, _) => expected
                .filter(|t| matches!(t, Ty::Named(n) if matches!(n.as_str(), "U8" | "U16" | "U32" | "U64" | "I8" | "I16" | "I32" | "I64")))
                .cloned()
                .unwrap_or_else(|| Ty::Named("U64".to_owned())),
            Expr::Bool(_, _) => Ty::Named("Bool".to_owned()),
            Expr::Str(_, _) => Ty::Named("Str".to_owned()),
            Expr::Ident(n, span) => {
                if let Some(ty) = lookup_scope_ty(scopes, n) {
                    return ty;
                }
                if let Some(ty) = self.concrete_const_tys.get(n) {
                    return ty.clone();
                }
                // Enum::Variant or Iface::Variant identifier (unit variant).
                if let Some((prefix, var_name)) = n.rsplit_once("::") {
                    if let Some(impls) = self.impls_by_iface.get(prefix)
                        && let Some(info) = impls.values().find(|i| i.variant_name == var_name)
                    {
                        let ret_name = mangle_ident(prefix);
                        *n = format!("{ret_name}__{}", info.variant_name);
                        return Ty::Named(ret_name);
                    }
                    if let Some(exp) = expected
                        && let Ty::Named(en_name) = exp
                        && let Some((orig, _)) = self.enum_origins.get(en_name)
                        && orig == prefix
                        && let Some(vmap) = self.enum_variants.get(en_name)
                        && let Some(vm) = vmap.get(var_name)
                    {
                        *n = vm.clone();
                        return exp.clone();
                    }
                    if let Some(e_decl) = self.generic_enums.get(prefix).copied()
                        && let Some(exp) = expected
                        && let Ty::Named(en_name) = exp
                        && let Some(vmap) = self.enum_variants.get(en_name)
                        && let Some(vm) = vmap.get(var_name)
                        && e_decl.variants.iter().any(|v| v.name == var_name)
                    {
                        *n = vm.clone();
                        return exp.clone();
                    }
                }
                if n == "None"
                    && let Some(exp @ Ty::Generic(gn, _)) = expected
                    && gn == "Option"
                {
                    return exp.clone();
                }
                if let Some(exp @ Ty::Named(en_name)) = expected
                    && let Some(vmap) = self.enum_variants.get(en_name)
                    && let Some(vm) = vmap.get(n.as_str())
                {
                    *n = vm.clone();
                    return exp.clone();
                }
                let _ = span;
                Ty::Named("U64".to_owned())
            }
            Expr::MethodCall {
                receiver,
                method,
                args,
                span,
            } => {
                let recv_ty = self.rewrite_expr(receiver, subst, scopes, None, depth);
                let mut arg_tys = Vec::with_capacity(args.len());
                for a in args.iter_mut() {
                    arg_tys.push(self.rewrite_expr(a, subst, scopes, None, depth));
                }
                if matches!(&recv_ty, Ty::Generic(n, _) if n == "Handle") {
                    return match method.as_str() {
                        "index" | "generation" => Ty::Named("U32".to_owned()),
                        "is_valid" => Ty::Named("Bool".to_owned()),
                        _ => Ty::Named("U64".to_owned()),
                    };
                }
                let base_recv = match &recv_ty {
                    Ty::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if let Ty::Named(ref rname) = *base_recv
                    && let Some(iface) = self.interfaces.get(rname).copied()
                    && let Some(im) = iface.methods.iter().find(|m| m.name == *method)
                {
                    let dispatch_name = format!("dispatch__{}__{}", mangle_ident(&iface.name), method);
                    let ret = self.resolve_ty(
                        &subst_ty(
                            &im.ret_ty,
                            &BTreeMap::from([("Self".to_owned(), Ty::Named(rname.clone()))]),
                        ),
                        *span,
                        depth,
                    );
                    let mut new_args = Vec::with_capacity(args.len() + 1);
                    new_args.push(self.self_arg(&dispatch_name, receiver, &recv_ty));
                    new_args.extend(args.iter().cloned());
                    *expr = Expr::Call {
                        callee: dispatch_name,
                        type_args: Vec::new(),
                        args: new_args,
                        span: *span,
                    };
                    return ret;
                }
                if let Some((iface_name, impl_fn_name)) = self.lookup_impl_for_method(&recv_ty, method) {
                    let ret = self
                        .concrete_fn_sigs
                        .get(&impl_fn_name)
                        .map(|(_, r)| r.clone())
                        .unwrap_or_else(|| {
                            self.interfaces
                                .get(&iface_name)
                                .and_then(|iface| iface.methods.iter().find(|m| m.name == *method))
                                .map(|im| im.ret_ty.clone())
                                .unwrap_or_else(|| Ty::Named("U64".to_owned()))
                        });
                    let mut new_args = Vec::with_capacity(args.len() + 1);
                    new_args.push(self.self_arg(&impl_fn_name, receiver, &recv_ty));
                    new_args.extend(args.iter().cloned());
                    *expr = Expr::Call {
                        callee: impl_fn_name,
                        type_args: Vec::new(),
                        args: new_args,
                        span: *span,
                    };
                    return ret;
                }
                Ty::Named("U64".to_owned())
            }
            Expr::Call {
                callee,
                type_args,
                args,
                span,
            } => {
                let resolved_targs: Vec<Ty> = type_args
                    .iter()
                    .map(|t| self.resolve_ty(&subst_ty(t, subst), *span, depth))
                    .collect();
                *type_args = Vec::new();

                // 1. Built-in Option/Result constructors.
                if callee == "Some" && args.len() == 1 {
                    let inner_exp = match expected {
                        Some(Ty::Generic(n, a)) if n == "Option" && a.len() == 1 => Some(&a[0]),
                        _ => None,
                    };
                    let vty = self.rewrite_expr(&mut args[0], subst, scopes, inner_exp, depth);
                    return Ty::Generic("Option".to_owned(), vec![inner_exp.cloned().unwrap_or(vty)]);
                }
                if callee == "Ok" && args.len() == 1 {
                    let (ok_exp, err_ty) = match expected {
                        Some(Ty::Generic(n, a)) if n == "Result" && a.len() == 2 => {
                            (Some(&a[0]), a[1].clone())
                        }
                        _ => (None, Ty::Named("U32".to_owned())),
                    };
                    let vty = self.rewrite_expr(&mut args[0], subst, scopes, ok_exp, depth);
                    return Ty::Generic(
                        "Result".to_owned(),
                        vec![ok_exp.cloned().unwrap_or(vty), err_ty],
                    );
                }
                if callee == "Err" && args.len() == 1 {
                    let (ok_ty, err_exp) = match expected {
                        Some(Ty::Generic(n, a)) if n == "Result" && a.len() == 2 => {
                            (a[0].clone(), Some(&a[1]))
                        }
                        _ => (Ty::Named("U64".to_owned()), None),
                    };
                    let vty = self.rewrite_expr(&mut args[0], subst, scopes, err_exp, depth);
                    return Ty::Generic(
                        "Result".to_owned(),
                        vec![ok_ty, err_exp.cloned().unwrap_or(vty)],
                    );
                }

                // 2. Interface::method(receiver, ...) or Interface::Variant(value).
                if let Some((prefix, member)) = callee.rsplit_once("::") {
                    if let Some(impls) = self.impls_by_iface.get(prefix)
                        && let Some(info) = impls.values().find(|i| i.variant_name == member)
                    {
                        let ret_name = mangle_ident(prefix);
                        let vm = format!("{ret_name}__{}", info.variant_name);
                        for a in args.iter_mut() {
                            let _ = self.rewrite_expr(a, subst, scopes, None, depth);
                        }
                        *callee = vm;
                        return Ty::Named(ret_name);
                    }
                    if let Some(iface) = self.interfaces.get(prefix).copied()
                        && let Some(im) = iface.methods.iter().find(|m| m.name == member)
                    {
                        let mut arg_tys = Vec::with_capacity(args.len());
                        for a in args.iter_mut() {
                            arg_tys.push(self.rewrite_expr(a, subst, scopes, None, depth));
                        }
                        let Some(recv_ty) = arg_tys.first() else {
                            return Ty::Named("U64".to_owned());
                        };
                        let base_recv = match recv_ty {
                            Ty::Ref { inner, .. } => inner.as_ref(),
                            other => other,
                        };
                        if let Ty::Named(rname) = base_recv
                            && rname == &mangle_ident(&iface.name)
                        {
                            let disp = format!("dispatch__{}__{member}", mangle_ident(&iface.name));
                            if let Some(first) = args.first_mut() {
                                *first = self.self_arg(&disp, first, recv_ty);
                            }
                            *callee = disp;
                            return self.resolve_ty(
                                &subst_ty(
                                    &im.ret_ty,
                                    &BTreeMap::from([("Self".to_owned(), base_recv.clone())]),
                                ),
                                *span,
                                depth,
                            );
                        }
                        let m_recv = mangle_ty(recv_ty);
                        if let Some(info) = self
                            .impls_by_iface
                            .get(prefix)
                            .and_then(|m| m.get(&m_recv))
                            && let Some(impl_fn) = info.methods.get(member)
                        {
                            let ret = self
                                .concrete_fn_sigs
                                .get(impl_fn)
                                .map(|(_, r)| r.clone())
                                .unwrap_or_else(|| im.ret_ty.clone());
                            *callee = impl_fn.clone();
                            return ret;
                        }
                        let _ = self.check_bound(prefix, recv_ty, *span);
                        return Ty::Named("U64".to_owned());
                    }

                    // 3. Built-in Handle::<T>::new(idx, gen) or Handle::new(idx, gen).
                    if prefix == "Handle" && member == "new" && args.len() == 2 {
                        for a in args.iter_mut() {
                            let _ = self.rewrite_expr(a, subst, scopes, None, depth);
                        }
                        let inner_ty = resolved_targs
                            .first()
                            .cloned()
                            .or_else(|| match expected {
                                Some(Ty::Generic(n, a)) if n == "Handle" && a.len() == 1 => {
                                    Some(a[0].clone())
                                }
                                _ => None,
                            })
                            .unwrap_or_else(|| Ty::Named("U64".to_owned()));
                        *callee = "handle_new".to_owned();
                        return Ty::Generic("Handle".to_owned(), vec![inner_ty]);
                    }

                    // 4. Generic enum constructor: Either::<L, R>::Left(v) or Either::Left(v).
                    if let Some(e_decl) = self.generic_enums.get(prefix).copied() {
                        let e_args = if !resolved_targs.is_empty() {
                            resolved_targs.clone()
                        } else if let Some(Ty::Named(en_name)) = expected
                            && let Some((orig, orig_args)) = self.enum_origins.get(en_name)
                            && orig == prefix
                        {
                            orig_args.clone()
                        } else {
                            Vec::new()
                        };
                        if !e_args.is_empty() {
                            if !self.validate_type_args(prefix, &e_decl.type_params, &e_args, *span)
                            {
                                for a in args.iter_mut() {
                                    let _ = self.rewrite_expr(a, subst, scopes, None, depth);
                                }
                                return Ty::Named(prefix.to_owned());
                            }
                            let concrete_enum =
                                self.instantiate_enum(e_decl, &e_args, *span, depth + 1);
                            let vm = self
                                .enum_variants
                                .get(&concrete_enum)
                                .and_then(|m| m.get(member))
                                .cloned()
                                .unwrap_or_else(|| format!("{concrete_enum}__{member}"));
                            let p_exp = self
                                .concrete_enum_payloads
                                .get(&concrete_enum)
                                .and_then(|pm| pm.get(&vm))
                                .and_then(|o| o.clone());
                            for (idx, a) in args.iter_mut().enumerate() {
                                let exp = if idx == 0 { p_exp.as_ref() } else { None };
                                let _ = self.rewrite_expr(a, subst, scopes, exp, depth);
                            }
                            *callee = vm;
                            return Ty::Named(concrete_enum);
                        }
                    }
                }

                // 4. Unqualified generic enum variant constructor inferred from expected type.
                if let Some(Ty::Named(en_name)) = expected
                    && let Some(vmap) = self.enum_variants.get(en_name)
                    && let Some(vm) = vmap.get(callee.as_str()).cloned()
                {
                    let p_exp = self
                        .concrete_enum_payloads
                        .get(en_name)
                        .and_then(|pm| pm.get(&vm))
                        .and_then(|o| o.clone());
                    for (idx, a) in args.iter_mut().enumerate() {
                        let exp = if idx == 0 { p_exp.as_ref() } else { None };
                        let _ = self.rewrite_expr(a, subst, scopes, exp, depth);
                    }
                    *callee = vm;
                    return Ty::Named(en_name.clone());
                }

                // 5. Generic function call (explicit turbofish or inferred from argument types).
                if let Some(f_decl) = self.generic_fns.get(callee.as_str()).copied() {
                    let mut arg_tys = Vec::with_capacity(args.len());
                    for a in args.iter_mut() {
                        arg_tys.push(self.rewrite_expr(a, subst, scopes, None, depth));
                    }
                    let f_args = if !resolved_targs.is_empty() {
                        resolved_targs
                    } else {
                        let tparam_set: BTreeSet<String> =
                            f_decl.type_params.iter().map(|tp| tp.name.clone()).collect();
                        let mut inferred_bindings = BTreeMap::new();
                        for (p, aty) in f_decl.params.iter().zip(arg_tys.iter()) {
                            self.unify_ty_pattern(&p.ty, aty, &mut inferred_bindings, &tparam_set);
                        }
                        if let Some(exp) = expected {
                            self.unify_ty_pattern(
                                &f_decl.ret_ty,
                                exp,
                                &mut inferred_bindings,
                                &tparam_set,
                            );
                        }
                        f_decl
                            .type_params
                            .iter()
                            .filter_map(|tp| inferred_bindings.get(&tp.name).cloned())
                            .collect()
                    };
                    let concrete_fn = self.instantiate_fn(f_decl, &f_args, *span, depth + 1);
                    let ret = self
                        .concrete_fn_sigs
                        .get(&concrete_fn)
                        .map(|(_, r)| r.clone())
                        .unwrap_or_else(|| Ty::Named("U64".to_owned()));
                    *callee = concrete_fn;
                    return ret;
                }

                // 6. Concrete function or extern call.
                let sig = self.concrete_fn_sigs.get(callee.as_str()).cloned();
                if let Some((ptys, rty)) = sig {
                    for (idx, a) in args.iter_mut().enumerate() {
                        let _ = self.rewrite_expr(a, subst, scopes, ptys.get(idx), depth);
                    }
                    rty
                } else {
                    for a in args.iter_mut() {
                        let _ = self.rewrite_expr(a, subst, scopes, None, depth);
                    }
                    Ty::Named("U64".to_owned())
                }
            }
            Expr::StructLit {
                name,
                type_args,
                fields,
                span,
            } => {
                let resolved_targs: Vec<Ty> = type_args
                    .iter()
                    .map(|t| self.resolve_ty(&subst_ty(t, subst), *span, depth))
                    .collect();
                *type_args = Vec::new();
                if let Some(s_decl) = self.generic_structs.get(name.as_str()).copied() {
                    let s_args = if !resolved_targs.is_empty() {
                        resolved_targs
                    } else if let Some(Ty::Named(sn)) = expected
                        && let Some((orig, orig_args)) = self.struct_origins.get(sn)
                        && orig == name
                    {
                        orig_args.clone()
                    } else {
                        Vec::new()
                    };
                    if !s_args.is_empty() {
                        if !self.validate_type_args(name, &s_decl.type_params, &s_args, *span) {
                            for (_, fval) in fields.iter_mut() {
                                let _ = self.rewrite_expr(fval, subst, scopes, None, depth);
                            }
                            return Ty::Named(name.clone());
                        }
                        let concrete_s = self.instantiate_struct(s_decl, &s_args, *span, depth + 1);
                        let fmap = self
                            .concrete_struct_fields
                            .get(&concrete_s)
                            .cloned()
                            .unwrap_or_default();
                        for (fname, fval) in fields.iter_mut() {
                            let _ = self.rewrite_expr(fval, subst, scopes, fmap.get(fname), depth);
                        }
                        *name = concrete_s.clone();
                        return Ty::Named(concrete_s);
                    }
                }
                let fmap = self
                    .concrete_struct_fields
                    .get(name.as_str())
                    .cloned()
                    .unwrap_or_default();
                for (fname, fval) in fields.iter_mut() {
                    let _ = self.rewrite_expr(fval, subst, scopes, fmap.get(fname), depth);
                }
                Ty::Named(name.clone())
            }
            Expr::Field { target, name, .. } => {
                let tgt_ty = self.rewrite_expr(target, subst, scopes, None, depth);
                self.resolve_field_ty(&tgt_ty, name)
            }
            Expr::Index { target, index, .. } => {
                let tgt_ty = self.rewrite_expr(target, subst, scopes, None, depth);
                let _ = self.rewrite_expr(index, subst, scopes, None, depth);
                match tgt_ty {
                    Ty::Array(inner, _) => *inner,
                    _ => Ty::Named("U64".to_owned()),
                }
            }
            Expr::ArrayLit(elems, _) => {
                let elem_exp = match expected {
                    Some(Ty::Array(inner, _)) => Some(inner.as_ref()),
                    _ => None,
                };
                let mut first_ty = elem_exp
                    .cloned()
                    .unwrap_or_else(|| Ty::Named("U64".to_owned()));
                for (idx, el) in elems.iter_mut().enumerate() {
                    let t = self.rewrite_expr(el, subst, scopes, elem_exp, depth);
                    if idx == 0 && elem_exp.is_none() {
                        first_ty = t;
                    }
                }
                Ty::Array(Box::new(first_ty), elems.len())
            }
            Expr::ArrayRepeat {
                value,
                len,
                len_param,
                span,
            } => {
                if let Some(p) = len_param.clone() {
                    if let Some(Ty::ConstInt(n)) = subst.get(&p) {
                        *len = *n;
                        *len_param = None;
                    } else {
                        self.errs.push(mono_diag(
                            crate::catalog::DIAG_GEN_CONST_ARG,
                            self.file,
                            *span,
                            format!(
                                "Unresolved const generic parameter '{p}' in array repeat length. Hint: declare '<const {p}: U32>' on the fn/struct or use a concrete integer length like '[U8; 32]'."
                            ),
                            FixKind::Mechanical,
                        ));
                    }
                }
                let elem_exp = match expected {
                    Some(Ty::Array(inner, _)) => Some(inner.as_ref()),
                    _ => None,
                };
                let ety = self.rewrite_expr(value, subst, scopes, elem_exp, depth);
                Ty::Array(Box::new(elem_exp.cloned().unwrap_or(ety)), *len)
            }
            Expr::Bin { op, lhs, rhs, .. } => {
                let lt = self.rewrite_expr(lhs, subst, scopes, None, depth);
                let _ = self.rewrite_expr(rhs, subst, scopes, None, depth);
                match op {
                    BinOp::Eq
                    | BinOp::Ne
                    | BinOp::Lt
                    | BinOp::Le
                    | BinOp::Gt
                    | BinOp::Ge
                    | BinOp::And
                    | BinOp::Or => Ty::Named("Bool".to_owned()),
                    _ => lt,
                }
            }
            Expr::Unary {
                op, expr: inner, ..
            } => {
                let it = self.rewrite_expr(inner, subst, scopes, None, depth);
                match op {
                    UnOp::Not => Ty::Named("Bool".to_owned()),
                    UnOp::Neg => Ty::Named("I64".to_owned()),
                    UnOp::BitNot => it,
                }
            }
            Expr::Borrow { is_mut, target, .. } => {
                let inner = self.rewrite_expr(target, subst, scopes, None, depth);
                Ty::Ref {
                    is_mut: *is_mut,
                    inner: Box::new(inner),
                }
            }
            Expr::Try(inner, _) => {
                let it = self.rewrite_expr(inner, subst, scopes, None, depth);
                match it {
                    Ty::Generic(n, a) if n == "Option" && a.len() == 1 => a[0].clone(),
                    Ty::Generic(n, a) if n == "Result" && a.len() == 2 => a[0].clone(),
                    _ => Ty::Named("U64".to_owned()),
                }
            }
            Expr::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let _ = self.rewrite_expr(cond, subst, scopes, None, depth);
                let br_ty = expected
                    .cloned()
                    .unwrap_or_else(|| Ty::Named("Unit".to_owned()));
                scopes.push(BTreeMap::new());
                self.rewrite_stmts(then_body, subst, scopes, &br_ty, depth);
                scopes.pop();
                scopes.push(BTreeMap::new());
                self.rewrite_stmts(else_body, subst, scopes, &br_ty, depth);
                scopes.pop();
                br_ty
            }
            Expr::Loop { body, .. } => {
                scopes.push(BTreeMap::new());
                self.rewrite_stmts(body, subst, scopes, &Ty::Named("Unit".to_owned()), depth);
                scopes.pop();
                Ty::Named("Unit".to_owned())
            }
            Expr::Match {
                scrutinee, arms, ..
            } => {
                let scr_ty = self.rewrite_expr(scrutinee, subst, scopes, None, depth);
                let mut res_ty = expected
                    .cloned()
                    .unwrap_or_else(|| Ty::Named("Unit".to_owned()));
                for arm in arms.iter_mut() {
                    let mut arm_scope = BTreeMap::new();
                    if let Ty::Named(ref en_name) = scr_ty {
                        if let Some(vmap) = self.enum_variants.get(en_name) {
                            let bare = arm
                                .pat
                                .rsplit_once("::")
                                .map(|(_, v)| v)
                                .unwrap_or(arm.pat.as_str());
                            if let Some(vm) = vmap.get(bare) {
                                arm.pat = vm.clone();
                            }
                        }
                        if let Some(ref b) = arm.binding {
                            let pty = self
                                .concrete_enum_payloads
                                .get(en_name)
                                .and_then(|pm| pm.get(&arm.pat))
                                .and_then(|o| o.clone())
                                .unwrap_or_else(|| Ty::Named("U64".to_owned()));
                            arm_scope.insert(b.clone(), pty);
                        }
                    } else if let Ty::Generic(ref gn, ref gargs) = scr_ty
                        && let Some(ref b) = arm.binding
                    {
                        let pty = match (gn.as_str(), arm.pat.as_str()) {
                            ("Option", "Some") if gargs.len() == 1 => gargs[0].clone(),
                            ("Result", "Ok") if gargs.len() == 2 => gargs[0].clone(),
                            ("Result", "Err") if gargs.len() == 2 => gargs[1].clone(),
                            _ => Ty::Named("U64".to_owned()),
                        };
                        arm_scope.insert(b.clone(), pty);
                    }
                    scopes.push(arm_scope);
                    let aty = self.rewrite_expr(&mut arm.expr, subst, scopes, expected, depth);
                    scopes.pop();
                    if matches!(res_ty, Ty::Named(ref n) if n == "Unit") {
                        res_ty = aty;
                    }
                }
                res_ty
            }
        }
    }
}

fn lookup_scope_ty(scopes: &[BTreeMap<String, Ty>], name: &str) -> Option<Ty> {
    for sc in scopes.iter().rev() {
        if let Some(t) = sc.get(name) {
            return Some(t.clone());
        }
    }
    None
}

fn collect_struct_deps(ty: &Ty, known: &BTreeSet<String>, out: &mut Vec<String>) {
    match ty {
        Ty::Named(n) => {
            if known.contains(n) {
                out.push(n.clone());
            }
        }
        Ty::Generic(_, args) => {
            for a in args {
                collect_struct_deps(a, known, out);
            }
        }
        Ty::Array(inner, _) | Ty::ArrayParam(inner, _) | Ty::Ref { inner, .. } => {
            collect_struct_deps(inner, known, out)
        }
        Ty::ConstInt(_) => {}
    }
}

fn topo_sort_structs(
    structs: Vec<crate::frontend::StructDecl>,
) -> Vec<crate::frontend::StructDecl> {
    let by_name: BTreeMap<String, crate::frontend::StructDecl> =
        structs.into_iter().map(|s| (s.name.clone(), s)).collect();
    let known: BTreeSet<String> = by_name.keys().cloned().collect();
    let mut visited = BTreeSet::new();
    let mut order = Vec::with_capacity(by_name.len());

    fn visit(
        name: &str,
        by_name: &BTreeMap<String, crate::frontend::StructDecl>,
        known: &BTreeSet<String>,
        visited: &mut BTreeSet<String>,
        order: &mut Vec<String>,
    ) {
        if !visited.insert(name.to_owned()) {
            return;
        }
        if let Some(s) = by_name.get(name) {
            let mut deps = Vec::new();
            for f in &s.fields {
                collect_struct_deps(&f.ty, known, &mut deps);
            }
            for dep in deps {
                visit(&dep, by_name, known, visited, order);
            }
        }
        order.push(name.to_owned());
    }

    for name in &known {
        visit(name, &by_name, &known, &mut visited, &mut order);
    }
    order
        .into_iter()
        .filter_map(|n| by_name.get(&n).cloned())
        .collect()
}

/// Monomorphizes all generic `struct`/`enum`/`fn` declarations and lowers closed static
/// `interface`/`impl` blocks into concrete AST declarations.
pub fn monomorphize_module(module: &Module) -> Result<Module, Vec<Diagnostic>> {
    if !needs_monomorphization(module) {
        return Ok(module.clone());
    }

    let mut generic_structs = BTreeMap::new();
    let mut generic_enums = BTreeMap::new();
    let mut generic_fns = BTreeMap::new();
    let mut interfaces = BTreeMap::new();

    for s in &module.structs {
        if !s.type_params.is_empty() {
            generic_structs.insert(s.name.clone(), s);
        }
    }
    for en in &module.enums {
        if !en.type_params.is_empty() {
            generic_enums.insert(en.name.clone(), en);
        }
    }
    for f in &module.functions {
        if !f.type_params.is_empty() {
            generic_fns.insert(f.name.clone(), f);
        }
    }
    for iface in &module.interfaces {
        interfaces.insert(iface.name.clone(), iface);
    }

    let mut ctx = MonoCtx {
        file: &module.file,
        generic_structs,
        generic_enums,
        generic_fns,
        interfaces,
        impls_by_iface: BTreeMap::new(),
        struct_origins: BTreeMap::new(),
        enum_origins: BTreeMap::new(),
        enum_variants: BTreeMap::new(),
        concrete_struct_fields: BTreeMap::new(),
        concrete_fn_sigs: BTreeMap::new(),
        concrete_const_tys: BTreeMap::new(),
        concrete_enum_payloads: BTreeMap::new(),
        done_structs: BTreeMap::new(),
        done_enums: BTreeMap::new(),
        done_fns: BTreeMap::new(),
        out_structs: Vec::new(),
        out_enums: Vec::new(),
        out_fns: Vec::new(),
        fn_queue: Vec::new(),
        instance_count: 0,
        halted: false,
        depth_reported: false,
        errs: Vec::new(),
    };

    // 1. Validate and lower `impl Interface for Type` blocks into concrete impl functions.
    let mut impl_fn_decls: Vec<(FnDecl, BTreeMap<String, Ty>)> = Vec::new();
    for imp in &module.impls {
        let Some(iface) = ctx.interfaces.get(&imp.interface_name).copied() else {
            ctx.errs.push(mono_diag(
                crate::catalog::DIAG_GEN_UNKNOWN_INTERFACE,
                &module.file,
                imp.span,
                format!(
                    "Unknown interface '{}'. Hint: declare 'interface {} {{ ... }}' before 'impl', or use free functions / 'match'.",
                    imp.interface_name, imp.interface_name
                ),
                FixKind::Mechanical,
            ));
            continue;
        };
        let resolved_target = ctx.resolve_ty(&imp.target_ty, imp.span, 0);
        let m_target = mangle_ty(&resolved_target);
        let already = ctx
            .impls_by_iface
            .get(&iface.name)
            .is_some_and(|m| m.contains_key(&m_target));
        if already {
            ctx.errs.push(mono_diag(
                crate::catalog::DIAG_GEN_DUP_IMPL,
                &module.file,
                imp.span,
                format!("Duplicate impl '{}' for '{}'.", iface.name, resolved_target),
                FixKind::Mechanical,
            ));
            continue;
        }
        let self_subst = BTreeMap::from([("Self".to_owned(), resolved_target.clone())]);
        let mut method_names = BTreeMap::new();
        for im in &iface.methods {
            let Some(found) = imp.methods.iter().find(|m| m.name == im.name) else {
                ctx.errs.push(mono_diag(
                    crate::catalog::DIAG_GEN_IMPL_MISSING,
                    &module.file,
                    imp.span,
                    format!(
                        "impl '{}' for '{}' missing method '{}'.",
                        iface.name, resolved_target, im.name
                    ),
                    FixKind::Mechanical,
                ));
                continue;
            };
            let exp_params: Vec<Ty> = im
                .params
                .iter()
                .map(|p| ctx.resolve_ty(&subst_ty(&p.ty, &self_subst), found.span, 0))
                .collect();
            let got_params: Vec<Ty> = found
                .params
                .iter()
                .map(|p| ctx.resolve_ty(&subst_ty(&p.ty, &self_subst), found.span, 0))
                .collect();
            let exp_ret = ctx.resolve_ty(&subst_ty(&im.ret_ty, &self_subst), found.span, 0);
            let got_ret = ctx.resolve_ty(&subst_ty(&found.ret_ty, &self_subst), found.span, 0);
            if exp_params != got_params || exp_ret != got_ret {
                ctx.errs.push(mono_diag(
                    crate::catalog::DIAG_GEN_IMPL_SIG,
                    &module.file,
                    found.span,
                    format!(
                        "Method '{}.{}' signature does not match interface '{}'.",
                        resolved_target, im.name, iface.name
                    ),
                    FixKind::SignatureWidening,
                ));
                continue;
            }
            let iface_eff = im.effects.as_deref().unwrap_or(&[]);
            let impl_eff = found.effects.as_deref().unwrap_or(&[]);
            if !effects_subset(impl_eff, iface_eff) {
                ctx.errs.push(mono_diag(
                    crate::catalog::DIAG_GEN_IMPL_EFFECT,
                    &module.file,
                    found.span,
                    format!(
                        "Method '{}.{}' declares effects outside interface '{}'.",
                        resolved_target, im.name, iface.name
                    ),
                    FixKind::CapabilityChange,
                ));
                continue;
            }
            let concrete_fn_name = format!(
                "impl__{}__{m_target}__{}",
                mangle_ident(&iface.name),
                im.name
            );
            let mut fn_decl = found.clone();
            fn_decl.name = concrete_fn_name.clone();
            fn_decl.is_pub = false;
            fn_decl.type_params.clear();
            for (p, pty) in fn_decl.params.iter_mut().zip(got_params.iter()) {
                p.ty = pty.clone();
            }
            fn_decl.ret_ty = got_ret.clone();
            if fn_decl.effects.is_none() {
                fn_decl.effects = im.effects.clone();
            }
            ctx.concrete_fn_sigs
                .insert(concrete_fn_name.clone(), (got_params, got_ret));
            method_names.insert(im.name.clone(), concrete_fn_name);
            impl_fn_decls.push((fn_decl, self_subst.clone()));
        }
        ctx.impls_by_iface
            .entry(iface.name.clone())
            .or_default()
            .insert(
                m_target,
                ImplInfo {
                    target_ty: resolved_target.clone(),
                    variant_name: variant_label_for_ty(&resolved_target),
                    methods: method_names,
                },
            );
    }

    // 2. Synthesize closed tagged enums and zero-vtable dispatch functions for each interface.
    let mut dispatch_fn_decls: Vec<FnDecl> = Vec::new();
    for iface in &module.interfaces {
        let Some(impl_map) = ctx.impls_by_iface.get(&iface.name).cloned() else {
            continue;
        };
        if impl_map.is_empty() {
            continue;
        }
        let enum_name = mangle_ident(&iface.name);
        let mut variants = Vec::with_capacity(impl_map.len());
        let mut vmap = BTreeMap::new();
        let mut payload_map = BTreeMap::new();
        for info in impl_map.values() {
            let vm = format!("{enum_name}__{}", info.variant_name);
            vmap.insert(info.variant_name.clone(), vm.clone());
            vmap.insert(vm.clone(), vm.clone());
            payload_map.insert(vm.clone(), Some(info.target_ty.clone()));
            variants.push(Variant {
                name: vm,
                payload: Some(info.target_ty.clone()),
            });
        }
        ctx.enum_variants.insert(enum_name.clone(), vmap);
        ctx.concrete_enum_payloads
            .insert(enum_name.clone(), payload_map);
        ctx.out_enums.push(EnumDecl {
            is_pub: iface.is_pub,
            name: enum_name.clone(),
            type_params: Vec::new(),
            variants,
            span: iface.span,
        });

        let iface_self_subst = BTreeMap::from([("Self".to_owned(), Ty::Named(enum_name.clone()))]);
        for im in &iface.methods {
            // A method without a `Self` receiver has no value to dispatch on.
            let has_receiver = im.params.first().is_some_and(|p| {
                let ty = match &p.ty {
                    Ty::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                matches!(ty, Ty::Named(n) if n == "Self")
            });
            if !has_receiver {
                continue;
            }
            let disp_name = format!("dispatch__{enum_name}__{}", im.name);
            let params: Vec<Param> = im
                .params
                .iter()
                .map(|p| Param {
                    name: p.name.clone(),
                    ty: ctx.resolve_ty(&subst_ty(&p.ty, &iface_self_subst), im.span, 0),
                })
                .collect();
            let ret_ty = ctx.resolve_ty(&subst_ty(&im.ret_ty, &iface_self_subst), im.span, 0);
            let first_param = params
                .first()
                .map(|p| p.name.clone())
                .unwrap_or_else(|| "self".to_owned());
            let mut arms = Vec::with_capacity(impl_map.len());
            for (idx, info) in impl_map.values().enumerate() {
                let Some(impl_fn) = info.methods.get(&im.name) else {
                    continue;
                };
                let bind = format!("sn_self_{idx}");
                let mut call_args = Vec::with_capacity(params.len());
                let self_arg = Expr::Ident(bind.clone(), im.span);
                let mut_disp = params
                    .first()
                    .is_some_and(|p| matches!(p.ty, Ty::Ref { is_mut: true, .. }));
                let impl_self_ref = ctx
                    .concrete_fn_sigs
                    .get(impl_fn)
                    .and_then(|(p, _)| p.first())
                    .and_then(|t| match t {
                        Ty::Ref { is_mut, .. } => Some(*is_mut),
                        _ => None,
                    });
                call_args.push(match impl_self_ref {
                    Some(false) => Expr::Borrow {
                        is_mut: false,
                        target: Box::new(self_arg),
                        span: im.span,
                    },
                    Some(true) if mut_disp => Expr::Borrow {
                        is_mut: true,
                        target: Box::new(self_arg),
                        span: im.span,
                    },
                    _ => self_arg,
                });
                for p in params.iter().skip(1) {
                    call_args.push(Expr::Ident(p.name.clone(), im.span));
                }
                arms.push(MatchArm {
                    pat: format!("{enum_name}__{}", info.variant_name),
                    binding: Some(bind),
                    expr: Expr::Call {
                        callee: impl_fn.clone(),
                        type_args: Vec::new(),
                        args: call_args,
                        span: im.span,
                    },
                });
            }
            let ptys: Vec<Ty> = params.iter().map(|p| p.ty.clone()).collect();
            ctx.concrete_fn_sigs
                .insert(disp_name.clone(), (ptys, ret_ty.clone()));
            dispatch_fn_decls.push(FnDecl {
                is_pub: iface.is_pub,
                attrs: ItemAttrs::default(),
                origin_module: module.file.clone(),
                name: disp_name,
                type_params: Vec::new(),
                params,
                ret_ty,
                effects: im.effects.clone(),
                contracts: Vec::new(),
                body: vec![Stmt::Expr(Expr::Match {
                    scrutinee: Box::new(Expr::Ident(first_param, im.span)),
                    arms,
                    span: im.span,
                })],
                span: iface.span,
            });
        }
    }

    // 3. Monomorphize non-generic structs, enums, consts, and externs.
    for s in &module.structs {
        if !s.type_params.is_empty() {
            continue;
        }
        let mut s2 = s.clone();
        let mut fmap = BTreeMap::new();
        for f in &mut s2.fields {
            f.ty = ctx.resolve_ty(&f.ty, s.span, 0);
            fmap.insert(f.name.clone(), f.ty.clone());
        }
        ctx.concrete_struct_fields.insert(s2.name.clone(), fmap);
        ctx.out_structs.push(s2);
    }
    for en in &module.enums {
        if !en.type_params.is_empty() {
            continue;
        }
        let mut e2 = en.clone();
        let mut vmap = BTreeMap::new();
        let mut payload_map = BTreeMap::new();
        for v in &mut e2.variants {
            if let Some(p) = &mut v.payload {
                *p = ctx.resolve_ty(p, en.span, 0);
            }
            vmap.insert(v.name.clone(), v.name.clone());
            payload_map.insert(v.name.clone(), v.payload.clone());
        }
        ctx.enum_variants.insert(e2.name.clone(), vmap);
        ctx.concrete_enum_payloads
            .insert(e2.name.clone(), payload_map);
        ctx.out_enums.push(e2);
    }
    let mut out_consts = Vec::with_capacity(module.consts.len());
    for c in &module.consts {
        let mut c2 = c.clone();
        c2.ty = ctx.resolve_ty(&c2.ty, c.span, 0);
        ctx.concrete_const_tys
            .insert(c2.name.clone(), c2.ty.clone());
        out_consts.push(c2);
    }
    let mut out_externs = Vec::with_capacity(module.externs.len());
    for ex in &module.externs {
        let mut ex2 = ex.clone();
        let mut ptys = Vec::with_capacity(ex2.params.len());
        for p in &mut ex2.params {
            p.ty = ctx.resolve_ty(&p.ty, ex.span, 0);
            ptys.push(p.ty.clone());
        }
        ex2.ret_ty = ctx.resolve_ty(&ex2.ret_ty, ex.span, 0);
        ctx.concrete_fn_sigs
            .insert(ex2.name.clone(), (ptys, ex2.ret_ty.clone()));
        out_externs.push(ex2);
    }

    // 4. Seed worklist with all non-generic functions, impl methods, and dispatchers.
    for f in &module.functions {
        if !f.type_params.is_empty() {
            continue;
        }
        let mut f2 = f.clone();
        let mut ptys = Vec::with_capacity(f2.params.len());
        for p in &mut f2.params {
            p.ty = ctx.resolve_ty(&p.ty, f.span, 0);
            ptys.push(p.ty.clone());
        }
        f2.ret_ty = ctx.resolve_ty(&f2.ret_ty, f.span, 0);
        ctx.concrete_fn_sigs
            .insert(f2.name.clone(), (ptys, f2.ret_ty.clone()));
        ctx.fn_queue.push((f2, BTreeMap::new(), 0));
    }
    for (f, subst) in impl_fn_decls {
        ctx.fn_queue.push((f, subst, 0));
    }
    for f in dispatch_fn_decls {
        ctx.fn_queue.push((f, BTreeMap::new(), 0));
    }

    // 5. Rewrite const values and drain the monomorphization worklist.
    let empty_subst = BTreeMap::new();
    for c in &mut out_consts {
        let mut scopes = vec![BTreeMap::new()];
        let _ = ctx.rewrite_expr(&mut c.value, &empty_subst, &mut scopes, Some(&c.ty), 0);
    }
    let mut cursor = 0usize;
    while cursor < ctx.fn_queue.len() {
        let (mut f, subst, depth) = ctx.fn_queue[cursor].clone();
        cursor += 1;
        let mut param_scope = BTreeMap::new();
        for p in &f.params {
            param_scope.insert(p.name.clone(), p.ty.clone());
        }
        let mut scopes = vec![param_scope];
        let ret_ty = f.ret_ty.clone();
        for ct in &mut f.contracts {
            if ct.is_ensures {
                let mut c_scope = BTreeMap::new();
                c_scope.insert("result".to_owned(), ret_ty.clone());
                scopes.push(c_scope);
                let _ = ctx.rewrite_expr(&mut ct.expr, &subst, &mut scopes, None, depth);
                scopes.pop();
            } else {
                let _ = ctx.rewrite_expr(&mut ct.expr, &subst, &mut scopes, None, depth);
                if let Some(ref mut fb) = ct.fallback {
                    let _ = ctx.rewrite_expr(fb, &subst, &mut scopes, Some(&ret_ty), depth);
                }
            }
        }
        ctx.rewrite_stmts(&mut f.body, &subst, &mut scopes, &ret_ty, depth);
        ctx.out_fns.push(f);
    }

    if !ctx.errs.is_empty() {
        return Err(ctx.errs);
    }

    let sorted_structs = topo_sort_structs(ctx.out_structs);
    Ok(Module {
        file: module.file.clone(),
        uses: Vec::new(),
        structs: sorted_structs,
        enums: ctx.out_enums,
        interfaces: Vec::new(),
        consts: out_consts,
        externs: out_externs,
        functions: ctx.out_fns,
        impls: Vec::new(),
    })
}

#[cfg(test)]
mod mono_validation_tests {
    use super::monomorphize_module;
    use crate::frontend::parse_module;

    fn mono_err_codes(src: &str) -> Vec<String> {
        let Ok(module) = parse_module("mono_val.sn", src) else {
            panic!("test source must parse");
        };
        match monomorphize_module(&module) {
            Ok(_) => Vec::new(),
            Err(diags) => diags.into_iter().map(|d| d.code).collect(),
        }
    }

    #[test]
    fn struct_literal_turbofish_enforces_arity_and_bounds() {
        let bad_arity = r#"
struct Pair<A, B> {
    a: A,
    b: B,
}

fn make() -> U64 {
    let _p = Pair::<U64> { a: 1, b: 2 };
    0
}
"#;
        let codes = mono_err_codes(bad_arity);
        assert!(
            codes.iter().any(|c| c == "GEN_ARITY"),
            "expected GEN_ARITY, got {codes:?}"
        );

        let bad_bound = r#"
interface Hashable {
    fn tag(self: Self) -> U64;
}

struct Boxed<T: Hashable> {
    v: T,
}

fn make() -> U64 {
    let _b = Boxed::<U64> { v: 7 };
    0
}
"#;
        let codes = mono_err_codes(bad_bound);
        assert!(
            codes.iter().any(|c| c == "GEN_BOUND_UNSAT"),
            "expected GEN_BOUND_UNSAT, got {codes:?}"
        );
    }

    #[test]
    fn enum_constructor_turbofish_enforces_arity_and_bounds() {
        let bad_arity = r#"
enum Either<L, R> {
    Left(L),
    Right(R),
}

fn make() -> U64 {
    let _e = Either::<U64>::Left(1);
    0
}
"#;
        let codes = mono_err_codes(bad_arity);
        assert!(
            codes.iter().any(|c| c == "GEN_ARITY"),
            "expected GEN_ARITY, got {codes:?}"
        );

        let bad_bound = r#"
interface Hashable {
    fn tag(self: Self) -> U64;
}

enum Holder<T: Hashable> {
    One(T),
}

fn make() -> U64 {
    let _h = Holder::<U64>::One(9);
    0
}
"#;
        let codes = mono_err_codes(bad_bound);
        assert!(
            codes.iter().any(|c| c == "GEN_BOUND_UNSAT"),
            "expected GEN_BOUND_UNSAT, got {codes:?}"
        );
    }
}

//! Types for nested values, as `Backend Tier 1` declares them.
//!
//! The emitter lowers an `if` or `match` result and an array item into a C
//! object. It takes the object type from the source value before it lowers that
//! value. A name that the value binds is not yet in scope, and a bit operation
//! has the type of its left operand. The verifier marks the type scope of such a
//! value and applies the same rules there.
//!
//! A name that a `let` binds in an `if` arm keeps its source type here. The
//! emitter gives it `U64`, which the language rules do not allow (issue #381).

use srx_sn::ir::{IrTy, ModuleIr};
use std::collections::BTreeMap;

/// The mark for the scope of a nested value. `#` cannot start a Shulni name.
const NESTED: &str = "#nested";

/// `var_tys`, marked as the scope of a nested value.
pub(crate) fn nested_tys(var_tys: &BTreeMap<String, IrTy>) -> BTreeMap<String, IrTy> {
    let mut tys = var_tys.clone();
    tys.insert(NESTED.to_owned(), IrTy::Unit);
    tys
}

/// True when `var_tys` types a nested value.
pub(crate) fn is_nested(var_tys: &BTreeMap<String, IrTy>) -> bool {
    var_tys.contains_key(NESTED)
}

/// The types for an arm value that binds the names in `bound`. The emitter types
/// it in the enclosing scope, so a new name is `U64`. A shadowed variable or
/// module constant keeps its outer type.
pub(crate) fn enclosing_arm_tys<'n>(
    module: &ModuleIr,
    var_tys: &BTreeMap<String, IrTy>,
    is_local: impl Fn(&str) -> bool,
    bound: impl Iterator<Item = &'n str>,
) -> BTreeMap<String, IrTy> {
    let mut tys = nested_tys(var_tys);
    for name in bound {
        let is_const = !is_local(name) && module.consts.iter().any(|c| c.name == name);
        if !is_const {
            tys.entry(name.to_owned()).or_insert(IrTy::U64);
        }
    }
    tys
}

/// The types for a `match` arm that the emitter types with its binding in scope.
/// It does this when it lowers the `match` directly, and for a nested arm that
/// returns the binding. The binding hides an outer name of the same spelling.
pub(crate) fn bound_arm_tys(
    var_tys: &BTreeMap<String, IrTy>,
    name: &str,
    payload: Option<IrTy>,
) -> BTreeMap<String, IrTy> {
    let dot_prefix = format!("{name}.");
    let mut tys = nested_tys(var_tys);
    tys.retain(|k, _| k != name && !k.starts_with(&dot_prefix));
    tys.extend(payload.map(|ty| (name.to_owned(), ty)));
    tys
}

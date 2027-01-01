//! Offline `naga` backend emitter behind a single-method trait.

use std::time::Instant;

use crate::types::{
    DiagnosticCode, MAX_PAYLOAD_BYTES, ShaderDiagnostic, ShaderError, ShaderTarget,
};

/// Single-method backend emitter abstraction isolating `naga` codegen.
pub trait ShaderBackendEmitter {
    /// Emits deterministic backend shader bytes for `target`.
    fn emit(&self, module: &naga::Module, target: ShaderTarget) -> Result<Vec<u8>, ShaderError>;
}

/// Default offline `naga` emitter supporting MSL, HLSL SM 5.0, SPIR-V, and WGSL.
#[derive(Clone, Copy, Debug, Default)]
pub struct NagaEmitter;

impl NagaEmitter {
    /// Emits deterministic backend bytes reusing an already-validated `ModuleInfo`.
    pub fn emit_with_info(
        &self,
        module: &naga::Module,
        info: &naga::valid::ModuleInfo,
        target: ShaderTarget,
    ) -> Result<Vec<u8>, ShaderError> {
        self.emit_with_deadline(module, info, target, "<module>", None, 0)
    }

    pub(crate) fn emit_with_deadline(
        &self,
        module: &naga::Module,
        info: &naga::valid::ModuleInfo,
        target: ShaderTarget,
        file: &str,
        deadline: Option<Instant>,
        timeout_ms: u32,
    ) -> Result<Vec<u8>, ShaderError> {
        check_deadline(file, deadline, timeout_ms)?;
        let bytes = match target {
            ShaderTarget::Wgsl => emit_wgsl(file, module, info)?,
            ShaderTarget::Msl => emit_msl(file, module, info)?,
            ShaderTarget::HlslSm5 => emit_hlsl(file, module, info)?,
            ShaderTarget::Spirv => emit_spirv(file, module, info)?,
        };
        check_deadline(file, deadline, timeout_ms)?;
        enforce_payload_cap(file, &bytes)?;
        Ok(bytes)
    }
}

impl ShaderBackendEmitter for NagaEmitter {
    fn emit(&self, module: &naga::Module, target: ShaderTarget) -> Result<Vec<u8>, ShaderError> {
        let mut validator = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::default(),
        );
        let info = validator
            .validate(module)
            .map_err(|err| ShaderError::emit("<module>", format!("validation failed: {err}")))?;
        self.emit_with_info(module, &info, target)
    }
}

fn check_deadline(
    file: &str,
    deadline: Option<Instant>,
    timeout_ms: u32,
) -> Result<(), ShaderError> {
    if let Some(at) = deadline
        && Instant::now() >= at
    {
        return Err(ShaderError::timeout(file, timeout_ms));
    }
    Ok(())
}

fn enforce_payload_cap(file: &str, bytes: &[u8]) -> Result<(), ShaderError> {
    if bytes.len() > MAX_PAYLOAD_BYTES {
        return Err(ShaderError::verify(ShaderDiagnostic::bounded(
            file,
            1,
            1,
            DiagnosticCode::Size,
            MAX_PAYLOAD_BYTES as u64,
            bytes.len() as u64,
            "emitted payload exceeds byte cap",
        )));
    }
    Ok(())
}

fn emit_wgsl(
    file: &str,
    module: &naga::Module,
    info: &naga::valid::ModuleInfo,
) -> Result<Vec<u8>, ShaderError> {
    let text = naga::back::wgsl::write_string(module, info, naga::back::wgsl::WriterFlags::empty())
        .map_err(|err| ShaderError::emit(file, format!("wgsl emit failed: {err}")))?;
    Ok(text.into_bytes())
}

fn emit_msl(
    file: &str,
    module: &naga::Module,
    info: &naga::valid::ModuleInfo,
) -> Result<Vec<u8>, ShaderError> {
    let mut binding_map = naga::back::msl::BindingMap::new();
    let mut next_buf: u8 = 0;
    let mut next_tex: u8 = 0;
    let mut next_samp: u8 = 0;

    for (_, gv) in module.global_variables.iter() {
        let Some(rb) = gv.binding else {
            continue;
        };
        let target = match gv.space {
            naga::AddressSpace::Uniform => {
                let slot = next_buf;
                next_buf = next_buf
                    .checked_add(1)
                    .ok_or_else(|| ShaderError::emit(file, "msl buffer slot overflow"))?;
                naga::back::msl::BindTarget {
                    buffer: Some(slot),
                    ..Default::default()
                }
            }
            naga::AddressSpace::Handle => match module.types[gv.ty].inner {
                naga::TypeInner::Image { .. } => {
                    let slot = next_tex;
                    next_tex = next_tex
                        .checked_add(1)
                        .ok_or_else(|| ShaderError::emit(file, "msl texture slot overflow"))?;
                    naga::back::msl::BindTarget {
                        texture: Some(slot),
                        ..Default::default()
                    }
                }
                naga::TypeInner::Sampler { .. } => {
                    let slot = next_samp;
                    next_samp = next_samp
                        .checked_add(1)
                        .ok_or_else(|| ShaderError::emit(file, "msl sampler slot overflow"))?;
                    naga::back::msl::BindTarget {
                        sampler: Some(naga::back::msl::BindSamplerTarget::Resource(slot)),
                        ..Default::default()
                    }
                }
                _ => continue,
            },
            _ => continue,
        };
        binding_map.insert(rb, target);
    }

    let mut per_entry_point_map = naga::back::msl::EntryPointResourceMap::new();
    for ep in &module.entry_points {
        per_entry_point_map.insert(
            ep.name.clone(),
            naga::back::msl::EntryPointResources {
                resources: binding_map.clone(),
                ..Default::default()
            },
        );
    }

    let options = naga::back::msl::Options {
        lang_version: (2, 1),
        per_entry_point_map,
        fake_missing_bindings: false,
        zero_initialize_workgroup_memory: true,
        force_loop_bounding: true,
        ..Default::default()
    };
    let pipeline_options = naga::back::msl::PipelineOptions::default();
    let (text, _translation_info) =
        naga::back::msl::write_string(module, info, &options, &pipeline_options)
            .map_err(|err| ShaderError::emit(file, format!("msl emit failed: {err}")))?;
    Ok(text.into_bytes())
}

const HLSL_MAX_USER_GROUP: u32 = 252;
const HLSL_SAMPLER_BUFFER_SPACE: u8 = 253;
const HLSL_STANDARD_SAMPLER_HEAP_SPACE: u8 = 254;
const HLSL_COMPARISON_SAMPLER_HEAP_SPACE: u8 = 255;
const HLSL_SM5_MAX_CBV: u32 = 14;
const HLSL_SM5_MAX_SRV: u32 = 128;
const HLSL_SM5_MAX_SAMPLERS: u32 = 16;

fn emit_hlsl(
    file: &str,
    module: &naga::Module,
    info: &naga::valid::ModuleInfo,
) -> Result<Vec<u8>, ShaderError> {
    let mut entries: Vec<(
        naga::ResourceBinding,
        naga::AddressSpace,
        naga::Handle<naga::Type>,
    )> = module
        .global_variables
        .iter()
        .filter_map(|(_, gv)| gv.binding.map(|rb| (rb, gv.space, gv.ty)))
        .collect();
    entries.sort_by_key(|(rb, _, _)| (rb.group, rb.binding));

    let mut binding_map = naga::back::hlsl::BindingMap::new();
    let mut next_cbv: std::collections::BTreeMap<u32, u32> = std::collections::BTreeMap::new();
    let mut next_srv: std::collections::BTreeMap<u32, u32> = std::collections::BTreeMap::new();
    let mut next_smp: std::collections::BTreeMap<u32, u32> = std::collections::BTreeMap::new();
    let mut sampler_groups: std::collections::BTreeSet<u32> = std::collections::BTreeSet::new();

    for (rb, space_kind, ty) in entries {
        if rb.group > HLSL_MAX_USER_GROUP {
            return Err(ShaderError::emit(
                file,
                "hlsl bind group exceeds reserved user space limit",
            ));
        }
        let space = u8::try_from(rb.group)
            .map_err(|_| ShaderError::emit(file, "hlsl register space overflow"))?;
        let register = match space_kind {
            naga::AddressSpace::Uniform => {
                alloc_dense_slot(file, &mut next_cbv, rb.group, HLSL_SM5_MAX_CBV, "cbv")?
            }
            naga::AddressSpace::Handle => match module.types[ty].inner {
                naga::TypeInner::Image { .. } => {
                    alloc_dense_slot(file, &mut next_srv, rb.group, HLSL_SM5_MAX_SRV, "srv")?
                }
                naga::TypeInner::Sampler { .. } => {
                    sampler_groups.insert(rb.group);
                    alloc_dense_slot(
                        file,
                        &mut next_smp,
                        rb.group,
                        HLSL_SM5_MAX_SAMPLERS,
                        "sampler",
                    )?
                }
                _ => continue,
            },
            _ => continue,
        };
        binding_map.insert(
            rb,
            naga::back::hlsl::BindTarget {
                space,
                register,
                binding_array_size: None,
                dynamic_storage_buffer_offsets_index: None,
                restrict_indexing: false,
            },
        );
    }

    let mut sampler_buffer_binding_map = naga::back::hlsl::SamplerIndexBufferBindingMap::new();
    for (idx, group) in sampler_groups.into_iter().enumerate() {
        let reg = u32::try_from(idx)
            .map_err(|_| ShaderError::emit(file, "hlsl sampler buffer index overflow"))?;
        sampler_buffer_binding_map.insert(
            naga::back::hlsl::SamplerIndexBufferKey { group },
            naga::back::hlsl::BindTarget {
                space: HLSL_SAMPLER_BUFFER_SPACE,
                register: reg,
                binding_array_size: None,
                dynamic_storage_buffer_offsets_index: None,
                restrict_indexing: false,
            },
        );
    }

    let sampler_heap_target = naga::back::hlsl::SamplerHeapBindTargets {
        standard_samplers: naga::back::hlsl::BindTarget {
            space: HLSL_STANDARD_SAMPLER_HEAP_SPACE,
            register: 0,
            binding_array_size: None,
            dynamic_storage_buffer_offsets_index: None,
            restrict_indexing: false,
        },
        comparison_samplers: naga::back::hlsl::BindTarget {
            space: HLSL_COMPARISON_SAMPLER_HEAP_SPACE,
            register: 0,
            binding_array_size: None,
            dynamic_storage_buffer_offsets_index: None,
            restrict_indexing: false,
        },
    };

    let options = naga::back::hlsl::Options {
        shader_model: naga::back::hlsl::ShaderModel::V5_0,
        binding_map,
        sampler_heap_target,
        sampler_buffer_binding_map,
        fake_missing_bindings: false,
        zero_initialize_workgroup_memory: true,
        restrict_indexing: true,
        force_loop_bounding: true,
        ..Default::default()
    };
    let pipeline_options = naga::back::hlsl::PipelineOptions::default();
    let mut text = String::new();
    let mut writer = naga::back::hlsl::Writer::new(&mut text, &options, &pipeline_options);
    writer
        .write(module, info, None)
        .map_err(|err| ShaderError::emit(file, format!("hlsl emit failed: {err}")))?;
    Ok(text.into_bytes())
}

fn alloc_dense_slot(
    file: &str,
    counters: &mut std::collections::BTreeMap<u32, u32>,
    group: u32,
    max_slots: u32,
    label: &str,
) -> Result<u32, ShaderError> {
    let slot = counters.entry(group).or_insert(0);
    let current = *slot;
    if current >= max_slots {
        return Err(ShaderError::emit(
            file,
            format!("hlsl {label} register count exceeds SM 5.0 limit ({max_slots})"),
        ));
    }
    *slot = current
        .checked_add(1)
        .ok_or_else(|| ShaderError::emit(file, format!("hlsl {label} slot overflow")))?;
    Ok(current)
}

fn emit_spirv(
    file: &str,
    module: &naga::Module,
    info: &naga::valid::ModuleInfo,
) -> Result<Vec<u8>, ShaderError> {
    let mut binding_map = naga::back::spv::BindingMap::new();
    for (_, gv) in module.global_variables.iter() {
        let Some(rb) = gv.binding else {
            continue;
        };
        binding_map.insert(
            rb,
            naga::back::spv::BindingInfo {
                descriptor_set: rb.group,
                binding: rb.binding,
                binding_array_size: None,
                external_texture: false,
            },
        );
    }

    let flags = naga::back::spv::WriterFlags::ADJUST_COORDINATE_SPACE
        | naga::back::spv::WriterFlags::LABEL_VARYINGS
        | naga::back::spv::WriterFlags::CLAMP_FRAG_DEPTH;
    let options = naga::back::spv::Options {
        lang_version: (1, 3),
        flags,
        fake_missing_bindings: false,
        binding_map,
        force_loop_bounding: true,
        ..Default::default()
    };
    let words = naga::back::spv::write_vec(module, info, &options, None)
        .map_err(|err| ShaderError::emit(file, format!("spirv emit failed: {err}")))?;
    let mut bytes = Vec::with_capacity(words.len().saturating_mul(4));
    for word in words {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    Ok(bytes)
}

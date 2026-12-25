//! Pure-Rust event-driven (`0 Hz` idle) ES module loader for `/learn/studio/`.

/// Zero-dependency ES module that fetches the SRI-pinned `sn_island.wasm`,
/// compiles `.sn` source strictly on user events, and leaves build-time static
/// output visible if WASM fails to load.
pub const STUDIO_BOOT_JS: &str = r##"const PRESETS=[
`pub fn add_pair(a: I64, b: I64) -> I64 ! {} {
    a + b
}
`,
`extern fn log_tick(v: I64) -> I64 ! { Io };

pub fn step(v: I64) -> I64 ! { Io } {
    log_tick(v)
}
`,
`extern fn log_tick(v: I64) -> I64 ! { Io };

pub fn leaky(v: I64) -> I64 ! {} {
    log_tick(v)
}
`,
`@crypto_leaf
pub fn kem_step() -> U64 ! {} {
    0
}
`,
`@no_trap
pub fn safe_div(n: U64, d: U64) -> U64 ! {} requires d > 0 else 0 {
    n / d
}
`,
`@no_trap
pub fn raw_div(n: U64, d: U64) -> U64 ! {} {
    n / d
}
`
];
const $=i=>document.getElementById(i),s=document.querySelector('script[data-island="studio"]');
const st=$("studio-status"),out=$("studio-out"),sg=$("studio-stage"),src=$("sn-src"),pre=$("sn-preset"),md=$("sn-mode"),btn=$("sn-run"),cp=$("studio-copy"),rs=$("studio-reset");
const say=(m,k)=>{if(st){st.textContent=m;if(k)st.dataset.state=k;}};
const node=(id,sub,k)=>{const g=$(id),t=$(id+"-sub");if(g&&k)g.dataset.state=k;if(t)t.textContent=sub;};
const lbl=el=>el&&el.options[el.selectedIndex]?el.options[el.selectedIndex].text:"";
if(!s||!src||!out||!pre||!md||!btn)say("Controls unavailable; showing static output.","warn");
else{
const wu=s.dataset.wasmUrl||"",wi=s.dataset.wasmIntegrity||"";
if(!wu||!wi)say("Integrity metadata unavailable; showing static output.","warn");
else(async()=>{try{
const res=await fetch(wu,{integrity:wi,credentials:"same-origin"});
if(!res.ok)throw new Error("HTTP "+res.status);
const {instance}=await WebAssembly.instantiate(await res.arrayBuffer(),{});
const ex=instance.exports;if(!ex.studio_init())throw new Error("init failed");
const te=new TextEncoder(),td=new TextDecoder();
const run=sync=>{
const cap=ex.studio_in_cap(),bytes=te.encode(src.value);
if(bytes.length>cap){say("Input exceeds "+cap+" B cap.","warn");return;}
new Uint8Array(ex.memory.buffer,ex.studio_in_ptr(),cap).set(bytes,0);
ex.studio_compile(bytes.length,+md.value||0);
const m=ex.memory.buffer,txt=td.decode(new Uint8Array(m,ex.studio_out_ptr(),ex.studio_out_len()));
const msg=td.decode(new Uint8Array(m,ex.studio_status_ptr(),ex.studio_status_len()));
out.textContent=txt;if(sg)sg.classList.add("studio-stage-live");
const err=/EFF_LEAK|C11_NO_CRYPTO|SN_NO_TRAP|SN_IR_|error|reject/i.test(msg);
const code=(msg.match(/EFF_LEAK|C11_NO_CRYPTO|SN_NO_TRAP_VIOLATION|SN_IR_\d+|SN_INV_\d+/)||[])[0]||"Checked";
say(msg,err?"danger":"ok");
node("sn-f1",bytes.length+" B source","info");
node("sn-f2",err?code:"Effect / Safety OK",err?"danger":"ok");
node("sn-f3",err?"Halted":"Bounded Frame",err?"warn":"info");
node("sn-f4",err?"Rejected":lbl(md).slice(0,22),err?"danger":"ok");
if(sync)history.replaceState(null,"","#preset="+(+pre.value||0)+"&mode="+(+md.value||0));
};
const pick=(el,v,d)=>{el.value=v;if(el.selectedIndex<0)el.value=d;};
const hp=new URLSearchParams(location.hash.slice(1));
if(hp.has("preset")){const i=+hp.get("preset");if(Number.isInteger(i)&&i>=0&&i<PRESETS.length){pre.value=String(i);src.value=PRESETS[i];}}
if(hp.has("mode"))pick(md,hp.get("mode")||"0","0");
pre.addEventListener("change",()=>{const i=+pre.value;if(Number.isInteger(i)&&i>=0&&i<PRESETS.length){src.value=PRESETS[i];run(1);}});
md.addEventListener("change",()=>run(1));
btn.addEventListener("click",()=>run(1));
if(cp)cp.addEventListener("click",()=>{
run(1);const ok=navigator.clipboard?.writeText;
if(!ok){say("Copy URL from address bar.","warn");return;}
navigator.clipboard.writeText(location.href).then(()=>{cp.textContent="Copied";say("Permalink copied.","info");setTimeout(()=>cp.textContent="Copy Permalink",1500);}).catch(()=>say("Copy URL from address bar.","warn"));
});
if(rs)rs.addEventListener("click",()=>{history.replaceState(null,"",location.pathname+location.search);pre.value="0";md.value="0";src.value=PRESETS[0];run(0);});
src.addEventListener("keydown",e=>{if((e.ctrlKey||e.metaKey)&&e.key==="Enter"){e.preventDefault();run(1);}});
run(0);
}catch(e){say("WASM studio failed ("+(e?.message||"error")+"); showing static output.","warn");}})();
}
"##;

#[cfg(test)]
mod tests {
    use super::STUDIO_BOOT_JS;

    #[test]
    fn hash_preset_and_mode_validation_guards_present_within_budget() {
        assert!(STUDIO_BOOT_JS.len() < 4096);
        assert!(STUDIO_BOOT_JS.contains("Number.isInteger(i)"));
        assert!(STUDIO_BOOT_JS.contains("el.selectedIndex<0"));
    }
}

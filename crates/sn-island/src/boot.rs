//! Pure-Rust event-driven (`0 Hz` idle) ES module loader for `/learn/studio/`.

/// Zero-dependency ES module that fetches the SRI-pinned `sn_island.wasm`,
/// compiles `.sn` source strictly on user events, and leaves build-time static
/// output visible if WASM fails to load.
pub const STUDIO_BOOT_JS: &str = r##"const $=i=>document.getElementById(i),s=document.querySelector('script[data-island="studio"]');
const st=$("studio-status"),out=$("studio-out"),sg=$("studio-stage"),src=$("sn-src"),pre=$("sn-preset"),md=$("sn-mode"),btn=$("sn-run"),cp=$("studio-copy"),rs=$("studio-reset");
const say=(m,k)=>{if(st){st.textContent=m;if(k)st.dataset.state=k;}};
const node=(id,sub,k)=>{const g=$(id),t=$(id+"-sub");if(g&&k)g.dataset.state=k;if(t)t.textContent=sub;};
const lbl=el=>el&&el.options[el.selectedIndex]?el.options[el.selectedIndex].text:"";
const presetSrc=i=>pre.options[i]?.dataset.sn||"";
if(!s||!src||!out||!pre||!md||!btn)say("Controls unavailable; static output.","warn");
else{
const wu=s.dataset.wasmUrl||"",wi=s.dataset.wasmIntegrity||"";
if(!wu||!wi)say("Integrity missing; static output.","warn");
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
const man=/manual:[1-9]/.test(msg);
const fix=/^(FIX PLAN|FIXED)/.test(msg);
const tone=err?"danger":man?"warn":"ok";
const code=(msg.match(/EFF_LEAK|C11_NO_CRYPTO|SN_NO_TRAP_VIOLATION|SN_IR_\d+|SN_INV_\d+/)||[])[0]||"Checked";
say(msg,tone);
node("sn-f1",bytes.length+" B source","info");
node("sn-f2",err?code:fix?"FixKind Plan":"Effect / Safety OK",tone);
node("sn-f3",err?"Halted":fix?"No Emit":"Bounded Frame",err?"warn":"info");
node("sn-f4",err?"Rejected":lbl(md).slice(0,22),tone);
if(sync)history.replaceState(null,"","#preset="+(+pre.value||0)+"&mode="+(+md.value||0));
};
const pick=(el,v,d)=>{el.value=v;if(el.selectedIndex<0)el.value=d;};
const hp=new URLSearchParams(location.hash.slice(1));
if(hp.has("preset")){const i=+hp.get("preset");if(Number.isInteger(i)&&i>=0&&i<pre.options.length){pre.value=String(i);src.value=presetSrc(i);}}
if(hp.has("mode"))pick(md,hp.get("mode")||"0","0");
pre.addEventListener("change",()=>{const i=+pre.value;if(Number.isInteger(i)&&i>=0&&i<pre.options.length){src.value=presetSrc(i);run(1);}});
md.addEventListener("change",()=>run(1));
btn.addEventListener("click",()=>run(1));
if(cp)cp.addEventListener("click",()=>{
run(1);const ok=navigator.clipboard?.writeText;
if(!ok){say("Copy URL from bar.","warn");return;}
navigator.clipboard.writeText(location.href).then(()=>{cp.textContent="Copied";say("Permalink copied.","info");setTimeout(()=>cp.textContent="Copy Permalink",1500);}).catch(()=>say("Copy URL from bar.","warn"));
});
if(rs)rs.addEventListener("click",()=>{history.replaceState(null,"",location.pathname+location.search);pre.value="0";md.value="0";src.value=presetSrc(0);run(0);});
src.addEventListener("keydown",e=>{if((e.ctrlKey||e.metaKey)&&e.key==="Enter"){e.preventDefault();run(1);}});
run(0);
}catch(e){say("WASM failed ("+(e?.message||"err")+"); static output.","warn");}})();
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

//! Build-time generator for `boot.js` keeping Rust and JS ABI offsets single-source.

use crate::protocol::{ARCADE_ABI_VERSION, ARCADE_MAGIC, ArcadeHeader, HEADER_SIZE};
use core::mem::offset_of;

/// Hard gzip budget for emitted `boot.js` (`4 KiB`).
pub const BOOT_JS_GZIP_HARD_CAP: usize = 4_096;

/// Render the minimal WebGL2 bootstrap JS module from Rust layout constants.
pub fn render_boot_js() -> String {
    let om = offset_of!(ArcadeHeader, magic);
    let ov = offset_of!(ArcadeHeader, abi_version);
    let oc = offset_of!(ArcadeHeader, cmd_bytes);
    let oa = offset_of!(ArcadeHeader, audio_event_count);
    let oh = offset_of!(ArcadeHeader, hud_offset);
    let ol = offset_of!(ArcadeHeader, hud_bytes);

    format!(
        r#"const MG={ARCADE_MAGIC},AB={ARCADE_ABI_VERSION},HD={HEADER_SIZE},OM={om},OV={ov},OC={oc},OA={oa},OH={oh},OL={ol};
const D=document,W=window,$=i=>D.getElementById(i),R=$("arcade-root"),S=D.querySelector('script[data-wasm-url]'),GM=+S?.dataset.gameId||1;
if(R&&S){{
const a=k=>$("arcade-"+k),C=a("canvas"),eS=$("arcade-streak"),eG=$("arcade-grade"),eR=$("arcade-rule");
const day=+S.dataset.seed||Date.now()/864e5|0,dec=new TextDecoder(),on=(e,v,f,o)=>e?.addEventListener(v,f,o),cl=(e,f)=>on(e,"click",f),tx=(e,v)=>{{if(e)e.textContent=v;}},tg=(k,v)=>R.classList.toggle(k,!!v),ap=(e,v)=>e?.setAttribute("aria-pressed",!!v+""),qc=(s,f)=>R.querySelectorAll(s).forEach(b=>cl(b,()=>f(b))),rf=requestAnimationFrame,cf=cancelAnimationFrame,mx=Math.max,mn=Math.min,GP=()=>navigator.getGamepads?.()[0],U8=Uint8Array,U1=Uint16Array,F3=Float32Array;
let ex,gl,P,ac,U={{}},M=[],raf=0,lt=0,cls=0,vis=1,idl=0,ov=0,ps=0,mt=0,pd=0,lc=255,pr=255,op=0,sm="",tx0=0;
if(W.matchMedia?.("(prefers-reduced-motion:reduce)").matches)op|=1;
const mb=()=>ex.memory.buffer,br=()=>C.getBoundingClientRect(),ok=()=>!D.hidden&&!cls&&vis&&!idl&&ex&&!raf,st=()=>{{if(raf){{cf(raf);raf=0;}}}},mu=()=>{{mt^=1;ap(a("mute"),mt);}},go=()=>{{lt=performance.now();raf=rf(fr);}},wk=()=>{{idl=0;if(ok())go();}},aw=()=>{{au();wk();}},rst=()=>{{op|=8;aw();}},sc=v=>{{cls=v;tg("arcade-active",!v);if(v)st();else if(ok())go();}};
const au=()=>{{if(!ac&&W.AudioContext)ac=new AudioContext();if(ac?.state==="suspended")ac.resume().catch(()=>{{}});}},fit=()=>{{if(!C)return;const b=br(),d=mn(2,W.devicePixelRatio||1),w=mx(320,Math.round((b.width||960)*d)),h=mx(180,Math.round((b.height||540)*d));if(C.width!==w||C.height!==h){{C.width=w;C.height=h;ex?.arcade_resize(w,h);}}}};
const cue=id=>{{if(mt||ac?.state!=="running")return;const t=ac.currentTime,co=()=>ac.createOscillator(),o=co(),o2=co(),o3=co(),g=ac.createGain(),f=ac.createBiquadFilter(),h=id===4||id===7,lo=id===1||h,fq=[0,110,440,293,185,220,523,98,392][id]||220,sv=(p,v)=>p.setValueAtTime(v,t),er=(p,v,d)=>p.exponentialRampToValueAtTime(v,t+d);o.type=lo?"sawtooth":"triangle";o2.type=o3.type="sine";sv(o.frequency,fq);er(o.frequency,mx(40,id===1?42:fq*1.2),.14);sv(o2.frequency,fq*(lo?.5:1.5));sv(o3.frequency,fq*(lo?.25:2));f.type="lowpass";f.Q.value=2.4;sv(f.frequency,id===5?620:1800);er(f.frequency,id===5?240:420,.18);sv(g.gain,.001);g.gain.linearRampToValueAtTime(.14,t+.012);er(g.gain,.001,.19);f.connect(g);g.connect(ac.destination);[o,o2,o3].forEach(z=>{{z.connect(f);z.start(t);z.stop(t+.2);}});if(!(op&1)&&(id>3||id===1))GP()?.vibrationActuator?.playEffect?.("dual-rumble",{{duration:h?110:55,strongMagnitude:h?.75:.35,weakMagnitude:.5}})?.catch(()=>{{}});}};
const ms=(y,s)=>{{const z=gl.createShader(y);gl.shaderSource(z,s);gl.compileShader(z);return z;}};
const mp=(v,f)=>{{const p=gl.createProgram(),u=n=>gl.getUniformLocation(p,n);gl.attachShader(p,ms(35633,v));gl.attachShader(p,ms(35632,f));gl.linkProgram(p);if(!gl.getProgramParameter(p,gl.LINK_STATUS))return null;U={{vp:u("uVP"),md:u("uModel"),ey:u("uEye"),co:u("uColor"),ma:u("uMat"),ti:u("uTime"),rp:u("uRipple")}};gl.enable(2929);return p;}};
const um=(id,v,tr,ln)=>{{const bf=(k,z)=>{{const b=gl.createBuffer();gl.bindBuffer(k,b);gl.bufferData(k,z,35044);return b;}};const vao=gl.createVertexArray();gl.bindVertexArray(vao);bf(34962,v);[0,1].forEach(i=>{{gl.enableVertexAttribArray(i);gl.vertexAttribPointer(i,3,5126,0,24,i*12);}});const tb=bf(34963,tr),lb=bf(34963,ln);gl.bindVertexArray(null);M[id]={{vao,tb,lb,tc:tr.length,lc:ln.length}};}};
const pa=()=>{{const gp=GP();if(!gp)return;const B=gp.buttons,x=gp.axes[0];pd|=x<-.5?1:x>.5?2:0;[[14,1],[15,2],[7,4],[0,8],[6,16],[1,32],[2,64],[3,128]].forEach(([i,b])=>{{if(B[i]?.pressed)pd|=b;}});}};
const rc=(buf,m,o,e)=>{{let c=o;const gf=x=>m.getFloat32(x,1),gu=x=>m.getUint16(x,1),g8=x=>m.getUint8(x),sl=(x,n)=>buf.slice(x,x+n),f3=(x,n)=>new F3(sl(x,n)),u4=(l,x)=>gl.uniform4f(l,gf(x),gf(x+4),gf(x+8),gf(x+12));while(c<e){{const k=g8(c++),n=[0,12,84,98,8,7][k];if(!n||c+n>e)break;if(k===1){{gl.viewport(0,0,C.width,C.height);gl.clearColor(gf(c),gf(c+4),gf(c+8),1);gl.clear(16640);c+=n;}}else if(k===2){{if(P){{gl.useProgram(P);gl.uniformMatrix4fv(U.vp,0,f3(c,64));gl.uniform3f(U.ey,gf(c+64),gf(c+68),gf(c+72));gl.uniform1f(U.ti,gf(c+76));gl.uniform1f(U.rp,gf(c+80));}}c+=n;}}else if(k===3){{const id=g8(c++),md=g8(c++),s=M[id];if(P&&s){{const l=md&1;gl.uniformMatrix4fv(U.md,0,f3(c,64));u4(U.co,c+64);u4(U.ma,c+80);gl.bindVertexArray(s.vao);gl.bindBuffer(34963,l?s.lb:s.tb);gl.drawElements(l?1:4,l?s.lc:s.tc,5123,0);}}c+=96;}}else if(k===4){{const vl=m.getUint32(c,1),fl=m.getUint32(c+4,1);c+=n;if(c+vl+fl>e)break;P=mp(dec.decode(new U8(buf,c,vl)),dec.decode(new U8(buf,c+vl,fl)));c+=vl+fl;}}else{{const id=g8(c++),v=gu(c)*24,t=gu(c+2)*2,l=gu(c+4)*2;c+=6;if(c+v+t+l>e)break;um(id,f3(c,v),new U1(sl(c+v,t)),new U1(sl(c+v+t,l)));c+=v+t+l;}}}}}};
const fr=n=>{{if(cls||!ex||!gl||D.hidden||!vis){{raf=0;return;}}const dt=mn(5e4,mx(1e3,Math.round((n-lt)*1e3)||16667));lt=n;pa();new U8(mb(),ex.arcade_input_ptr(),4).set([pd,lc,pr,op]);pd=0;lc=255;pr=255;op&=~8;ex.arcade_tick(dt);ex.arcade_render();const p=ex.arcade_cmd_ptr(),buf=mb(),m=new DataView(buf),bl=buf.byteLength,g=x=>m.getUint32(x,1);if(!p||p+HD>bl||g(p+OM)!==MG||g(p+OV)!==AB)return sc(1);const na=mn(16,g(p+OA)),s=p+HD+na,cl2=g(p+OC);if(s+cl2>bl)return sc(1);for(let i=0;i<na;i++)cue(m.getUint8(p+HD+i));rc(buf,m,s,s+cl2);const ho=g(p+OH),hl=g(p+OL);if(hl>0&&p+ho+hl<=bl)try{{const h=JSON.parse(dec.decode(new U8(buf,p+ho,hl)));sm=h.summary||"";["wave","hp","score","focus"].forEach(k=>tx(a(k),h[k]));tx(a("sram"),h.sram_kib);tx(eS,h.streak);tx(a("mult"),(h.mult||1)+"x");tx(eG,h.grade);tx(eR,h.rule_sn||"");tx(a("status"),h.caption);[["veil",h.veil],["preset",h.preset],["xray",h.xray],["focus",h.focus_on],["boss",h.boss_hp>0],["danger",h.hp<=30],["perfect",h.perfect],["win",h.won],["over",h.over&&!h.won]].forEach(([k,v])=>tg("arcade-"+k+"-open",v));tg("arcade-overdrive",h.overdrive);ps=!!h.preset;ov=!!(h.over||h.won);idl=!!(h.veil||ov);}}catch{{}}raf=idl?0:rf(fr);}};
on(W,"keydown",e=>{{if(cls||!ex||!vis)return;const ae=D.activeElement;if(ae&&ae!==D.body&&!R.contains(ae))return;const k=e.key.toLowerCase(),km={{arrowleft:1,a:1,h:1,arrowright:2,d:2,l:2,f:4,1:4,p:8,2:8,e:16,3:16," ":32,x:64,"`":64,escape:128}};if(k==="m")return mu();if((k==="r"||k==="enter")&&ov)return e.preventDefault(),rst();if(ps&&k>="1"&&k<="3")return pr=+k-1,aw();if(km[k]){{pd|=km[k];if(k===" "||k==="x"||k==="`")e.preventDefault();if(k==="escape")ae?.blur?.();wk();}}}});
cl(C,e=>{{const b=br();lc=mn(2,mx(0,(e.clientX-b.left)/b.width*3|0));R.focus?.();aw();}});
on(C,"touchstart",e=>{{tx0=e.touches[0].clientX;aw();}},{{passive:1}});
on(C,"touchend",e=>{{const dx=e.changedTouches[0].clientX-tx0;if(Math.abs(dx)>24){{pd|=dx<0?1:2;wk();}}}},{{passive:1}});
qc(".arcade-result",rst);qc("[data-preset]",b=>{{pr=+b.dataset.preset;aw();}});qc("[data-act]",b=>{{pd|=+b.dataset.act;aw();}});qc(".arcade-veil",()=>{{pd|=128;aw();}});
cl($("arcade-cvd"),e=>{{op^=2;ap(e.currentTarget,op&2);aw();}});cl(a("mute"),mu);cl(a("classic"),()=>sc(!cls));cl(a("xray-btn"),()=>{{pd|=64;wk();}});
cl(a("copy"),e=>{{const b=e.currentTarget;if(sm&&navigator.clipboard)navigator.clipboard.writeText(sm).then(()=>{{tx(b,"Copied!");setTimeout(()=>tx(b,"Copy Rank Summary"),1500);}}).catch(()=>{{}});}});cl(a("start"),rst);on(W,"resize",fit);
if(W.IntersectionObserver)new IntersectionObserver(es=>{{vis=es.some(e=>e.isIntersecting);if(!vis)st();else if(ok())go();}},{{threshold:.01}}).observe(R);
(async()=>{{gl=C?.getContext("webgl2",{{antialias:1,alpha:0}});if(!gl)return;const{{wasmUrl:wu,wasmIntegrity:wi}}=S.dataset;if(!wu||!wi)return sc(1);const r=await fetch(wu,{{integrity:wi,credentials:"same-origin"}});if(!r.ok)return sc(1);const mod=await WebAssembly.instantiate(await r.arrayBuffer(),{{}});ex=mod.instance.exports;fit();if(ex.arcade_init(GM,day,C.width,C.height,op))return;on(C,"webglcontextlost",e=>{{e.preventDefault();sc(1);}});on(C,"webglcontextrestored",()=>{{fit();ex.arcade_resize(C.width,C.height);sc(0);wk();}});on(D,"visibilitychange",()=>{{if(ok())go();}});sc(0);if(vis&&!D.hidden)go();}})().catch(()=>sc(1));
}}
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boot_js_fails_closed_without_sri_and_pins_same_origin() {
        let js = render_boot_js();
        assert!(js.contains("if(!wu||!wi)return sc(1);"));
        assert!(js.contains(r#"fetch(wu,{integrity:wi,credentials:"same-origin"})"#));
        assert!(js.contains("if(!p||p+HD>bl||g(p+OM)!==MG||g(p+OV)!==AB)return sc(1);"));
        assert!(js.contains("if(s+cl2>bl)return sc(1);"));
        assert!(js.contains("if(!n||c+n>e)break;"));
        assert!(js.contains("if(c+v+t+l>e)break;"));
        assert!(!js.contains(":void 0"));
        assert!(js.len() < BOOT_JS_GZIP_HARD_CAP * 2);
    }
}

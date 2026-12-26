//! Five GLSL ES 3.00 shader pairs (`<= 24,576 B` raw combined) with RGBM fallback.

/// Fullscreen triangle vertex shader shared by Bake, Bloom, and Composite passes.
pub const VS_FULL: &str = r#"#version 300 es
precision highp float;
out vec2 vUv;
void main(){
  vec2 p=vec2(float((gl_VertexID<<1)&2),float(gl_VertexID&2));
  vUv=p;
  gl_Position=vec4(p*2.0-1.0,0.0,1.0);
}"#;

/// Pass 0: Procedural tileable PBR albedo/roughness/normal + corrugated metal baker.
pub const FS_BAKE: &str = r#"#version 300 es
precision highp float;
in vec2 vUv;
uniform float uMode;
out vec4 o;
float h(vec2 p){return fract(sin(dot(p,vec2(127.1,311.7)))*43758.5453);}
float n2(vec2 p){
  vec2 i=floor(p),f=fract(p);f=f*f*(3.0-2.0*f);
  return mix(mix(h(i),h(i+vec2(1,0)),f.x),mix(h(i+vec2(0,1)),h(i+vec2(1,1)),f.x),f.y);
}
float fbm(vec2 p){float s=0.0,a=0.5;for(int i=0;i<4;i++){s+=a*n2(p);p*=2.03;a*=0.5;}return s;}
void main(){
  if(uMode<0.5){
    // Surface albedo + roughness(a) with wet puddle mask.
    float g=fbm(vUv*12.0);
    float seam=step(0.96,fract(vUv.x*4.0))+step(0.96,fract(vUv.y*4.0));
    float pud=smoothstep(0.54,0.68,fbm(vUv*5.0+3.1));
    float rough=mix(clamp(0.42+g*0.32,0.18,0.86),0.06,pud);
    vec3 col=mix(vec3(0.24,0.27,0.32)*(0.82+0.34*g),vec3(0.11,0.13,0.17),min(seam,1.0));
    o=vec4(col,rough);
  }else if(uMode<1.5){
    // Tangent-space normal derived from height field.
    float e=0.004;
    float cx=fbm((vUv+vec2(e,0))*14.0)-fbm((vUv-vec2(e,0))*14.0);
    float cy=fbm((vUv+vec2(0,e))*14.0)-fbm((vUv-vec2(0,e))*14.0);
    vec3 n=normalize(vec3(-cx*2.8,-cy*2.8,1.0));
    o=vec4(n*0.5+0.5,1.0);
  }else{
    // Procedural sky/studio RGBM-safe environment map.
    float y=vUv.y;
    vec3 sky=mix(vec3(0.06,0.10,0.18),vec3(0.28,0.52,0.86),smoothstep(0.0,1.0,y));
    float band=exp(-pow((y-0.55)*9.0,2.0))*0.9;
    float sun=pow(max(dot(normalize(vec3(vUv*2.0-1.0,0.8)),normalize(vec3(-0.35,0.65,0.55))),0.0),32.0);
    vec3 hdr=sky+vec3(0.18,0.38,0.62)*band+vec3(1.8,1.5,1.1)*sun;
    float mx=max(max(hdr.r,hdr.g),max(hdr.b,1e-4));
    float m=clamp(ceil(mx*255.0/6.0)/255.0,0.0,1.0);
    o=vec4(hdr/(m*6.0+1e-4),m);
  }
}"#;

/// Pass 1: Instanced shadow-depth vertex & fragment shader.
pub const VS_SHADOW: &str = r#"#version 300 es
precision highp float;
layout(location=0) in vec3 aPos;
layout(location=3) in mat4 iMod;
uniform mat4 uLvp;
void main(){gl_Position=uLvp*iMod*vec4(aPos,1.0);}"#;

pub const FS_SHADOW: &str = r#"#version 300 es
precision mediump float;
void main(){}"#;

/// Pass 2: Instanced Forward PBR + GGX + Cubemap IBL + PCF Shadow + Wet Puddles.
pub const VS_PBR: &str = r#"#version 300 es
precision highp float;
layout(location=0) in vec3 aPos;
layout(location=1) in vec3 aNrm;
layout(location=2) in vec2 aUv;
layout(location=3) in mat4 iMod;
layout(location=7) in vec4 iCol;
uniform mat4 uVp;
uniform mat4 uLvp;
out vec3 vW;
out vec3 vN;
out vec2 vUv;
out vec4 vCol;
out vec4 vSh;
void main(){
  vec4 wp=iMod*vec4(aPos,1.0);
  vW=wp.xyz;
  vN=normalize(mat3(iMod)*aNrm);
  vUv=aUv;
  vCol=iCol;
  vSh=uLvp*wp;
  gl_Position=uVp*wp;
}"#;

pub const FS_PBR: &str = r#"#version 300 es
precision highp float;
in vec3 vW;
in vec3 vN;
in vec2 vUv;
in vec4 vCol;
in vec4 vSh;
uniform vec3 uEye;
uniform vec3 uLd;
uniform vec3 uLc;
uniform vec3 uFogC;
uniform float uFogD;
uniform float uPud;
uniform float uUseRgbm;
uniform sampler2D uTexA;
uniform sampler2D uTexN;
uniform sampler2D uEnv;
uniform sampler2D uShadow;
out vec4 o;
vec3 decEnv(vec2 uv){
  vec4 s=texture(uEnv,uv);
  return s.rgb*(s.a*6.0)*(uUseRgbm>0.5?0.85:1.0);
}
float shPcf(vec4 sc,float ndl){
  vec3 p=sc.xyz/max(sc.w,1e-4)*0.5+0.5;
  if(p.x<0.0||p.x>1.0||p.y<0.0||p.y>1.0||p.z>1.0)return 1.0;
  float b=max(0.0025*(1.0-ndl),0.0008);
  vec2 ts=1.0/vec2(textureSize(uShadow,0));
  float s=0.0;
  s+=p.z-b<=texture(uShadow,p.xy+ts*vec2(-0.7,-0.7)).r?1.0:0.0;
  s+=p.z-b<=texture(uShadow,p.xy+ts*vec2( 0.7,-0.7)).r?1.0:0.0;
  s+=p.z-b<=texture(uShadow,p.xy+ts*vec2(-0.7, 0.7)).r?1.0:0.0;
  s+=p.z-b<=texture(uShadow,p.xy+ts*vec2( 0.7, 0.7)).r?1.0:0.0;
  return s*0.25;
}
void main(){
  vec2 tuv=vW.xz*0.18+vUv*0.35;
  vec4 alb=texture(uTexA,tuv);
  vec3 tn=texture(uTexN,tuv).xyz*2.0-1.0;
  vec3 N=normalize(vN+vec3(tn.x,0.0,tn.y)*0.18);
  vec3 V=normalize(uEye-vW);
  vec3 L=normalize(uLd);
  vec3 H=normalize(L+V);
  float ndl=max(dot(N,L),0.0);
  float ndv=max(dot(N,V),1e-3);
  float ndh=max(dot(N,H),0.0);
  float floorMask=smoothstep(0.35,0.02,vW.y);
  float rough=mix(clamp(alb.a,0.16,0.82),mix(alb.a,0.06,uPud),floorMask);
  float a2=rough*rough*rough*rough;
  float d=(ndh*ndh*(a2-1.0)+1.0);
  float D=a2/(3.14159*d*d+1e-4);
  vec3 F0=mix(vec3(0.04),vCol.rgb,0.35);
  vec3 F=F0+(1.0-F0)*pow(1.0-ndv,5.0);
  vec3 base=vCol.rgb*mix(vec3(1.0),alb.rgb*2.1,0.55);
  float sh=shPcf(vSh,ndl);
  vec3 dir=(base*(1.0-F)+F*D*0.28)*uLc*ndl*sh;
  vec3 R=reflect(-V,N);
  vec2 euv=vec2(atan(R.z,R.x)*0.15915+0.5,R.y*0.5+0.5);
  vec3 ibl=decEnv(euv)*mix(0.32,0.95,1.0-rough);
  float pudStreak=floorMask*uPud*pow(max(dot(R,L),0.0),42.0)*1.3;
  float ao=0.55+0.45*clamp(vW.y*0.9,0.0,1.0);
  vec3 lit=(dir+base*0.24*ao+ibl*F*0.55+uLc*pudStreak)+vCol.rgb*vCol.a*0.82;
  float dist=length(uEye-vW);
  float fog=1.0-exp(-uFogD*uFogD*dist*dist);
  vec3 col=mix(lit,uFogC,clamp(fog,0.0,0.88));
  o=vec4(col,1.0);
}"#;

/// Pass 3: Half-res `SceneCopy` + 3-tap RGB chromatic dispersion refraction (Match-3 gems).
pub const VS_GEM: &str = r#"#version 300 es
precision highp float;
layout(location=0) in vec3 aPos;
layout(location=1) in vec3 aNrm;
layout(location=3) in mat4 iMod;
layout(location=7) in vec4 iCol;
uniform mat4 uVp;
out vec3 vW;
out vec3 vN;
out vec4 vCol;
out vec4 vClip;
void main(){
  vec4 wp=iMod*vec4(aPos,1.0);
  vW=wp.xyz;
  vN=normalize(mat3(iMod)*aNrm);
  vCol=iCol;
  vClip=uVp*wp;
  gl_Position=vClip;
}"#;

pub const FS_GEM: &str = r#"#version 300 es
precision highp float;
in vec3 vW;
in vec3 vN;
in vec4 vCol;
in vec4 vClip;
uniform vec3 uEye;
uniform vec3 uLd;
uniform float uUseRgbm;
uniform sampler2D uSceneCopy;
uniform sampler2D uEnv;
out vec4 o;
vec3 decEnv(vec2 uv){
  vec4 s=texture(uEnv,uv);
  return s.rgb*(s.a*6.0)*(uUseRgbm>0.5?0.85:1.0);
}
void main(){
  vec3 N=normalize(vN);
  vec3 V=normalize(uEye-vW);
  vec3 L=normalize(uLd);
  vec2 suv=(vClip.xy/max(vClip.w,1e-4))*0.5+0.5;
  vec2 disp=N.xy*0.028;
  float r=texture(uSceneCopy,clamp(suv+disp*1.25,0.002,0.998)).r;
  float g=texture(uSceneCopy,clamp(suv+disp*1.00,0.002,0.998)).g;
  float b=texture(uSceneCopy,clamp(suv+disp*0.75,0.002,0.998)).b;
  vec3 beer=exp(-(vec3(1.0)-vCol.rgb)*vCol.a*1.75);
  vec3 refr=vec3(r,g,b)*beer;
  float fres=pow(1.0-max(dot(N,V),0.0),3.2);
  vec3 R=reflect(-V,N);
  vec2 euv=vec2(atan(R.z,R.x)*0.15915+0.5,R.y*0.5+0.5);
  vec3 spec=decEnv(euv)*fres*0.52+vec3(1.0)*pow(max(dot(N,normalize(L+V)),0.0),64.0)*0.90;
  float internal=pow(max(dot(N,vec3(0.0,0.0,1.0)),0.0),2.0)*0.24;
  vec3 col=refr*0.76+vCol.rgb*(0.30+internal)+spec;
  o=vec4(col,1.0);
}"#;

/// Pass 4a: Quarter-res bright-pass + separable Kawase blur.
pub const FS_BLOOM: &str = r#"#version 300 es
precision highp float;
in vec2 vUv;
uniform sampler2D uSrc;
uniform vec2 uStep;
uniform float uThresh;
out vec4 o;
void main(){
  if(uThresh>0.0){
    vec3 c=texture(uSrc,vUv).rgb;
    float lum=dot(c,vec3(0.2126,0.7152,0.0722));
    float w=smoothstep(uThresh,uThresh+0.35,lum);
    o=vec4(c*w,1.0);
  }else{
    vec3 s=texture(uSrc,vUv+vec2( uStep.x, uStep.y)).rgb;
    s+=texture(uSrc,vUv+vec2(-uStep.x, uStep.y)).rgb;
    s+=texture(uSrc,vUv+vec2( uStep.x,-uStep.y)).rgb;
    s+=texture(uSrc,vUv+vec2(-uStep.x,-uStep.y)).rgb;
    o=vec4(s*0.25,1.0);
  }
}"#;

/// Pass 4b: ACES filmic tonemap + vignette + IGN anti-banding dither.
pub const FS_COMPOSITE: &str = r#"#version 300 es
precision highp float;
in vec2 vUv;
uniform sampler2D uScene;
uniform sampler2D uBloom;
uniform float uExp;
uniform float uBloomS;
uniform float uVig;
uniform float uFlash;
out vec4 o;
vec3 aces(vec3 x){return clamp((x*(2.51*x+0.03))/(x*(2.43*x+0.59)+0.14),0.0,1.0);}
void main(){
  vec3 c=texture(uScene,vUv).rgb+texture(uBloom,vUv).rgb*uBloomS;
  c*=uExp;
  c=aces(c);
  vec2 q=vUv-0.5;
  c*=1.0-dot(q,q)*uVig*1.6;
  c+=vec3(uFlash*0.24);
  float ign=fract(52.9829189*fract(dot(gl_FragCoord.xy,vec2(0.06711056,0.00583715))));
  c+=(ign-0.5)/255.0;
  o=vec4(pow(max(c,0.0),vec3(1.0/2.2)),1.0);
}"#;

/// Return total raw byte length of all shader sources (hard gate: `<= 24,576 B`).
pub const fn total_glsl_bytes() -> usize {
    VS_FULL.len()
        + FS_BAKE.len()
        + VS_SHADOW.len()
        + FS_SHADOW.len()
        + VS_PBR.len()
        + FS_PBR.len()
        + VS_GEM.len()
        + FS_GEM.len()
        + FS_BLOOM.len()
        + FS_COMPOSITE.len()
}

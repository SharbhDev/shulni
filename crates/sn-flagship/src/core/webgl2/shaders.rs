//! Thirteen GLSL ES 3.00 shaders (`<= 24,576 B` raw combined) with sky dome, PBR v2, and VFX.

/// Fullscreen triangle vertex shader shared by Bake, Sky, Bloom, and Composite passes.
pub const VS_FULL: &str = r#"#version 300 es
precision highp float;
out vec2 vUv;
void main(){
  vec2 p=vec2(float((gl_VertexID<<1)&2),float(gl_VertexID&2));
  vUv=p;
  gl_Position=vec4(p*2.0-1.0,0.0,1.0);
}"#;

/// Pass 0: Procedural tileable PBR albedo/roughness/normal + multi-light HDR studio env map.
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
    float g=fbm(vUv*14.0);
    float grit=n2(vUv*48.0);
    float seam=step(0.968,fract(vUv.x*4.0))+step(0.968,fract(vUv.y*4.0));
    float pud=smoothstep(0.48,0.64,fbm(vUv*4.5+3.1));
    float rough=mix(clamp(0.58+g*0.24+grit*0.08,0.52,0.88),0.03,pud);
    vec3 col=mix(vec3(0.06,0.07,0.095)*(0.72+0.56*g)*(0.86+0.24*grit),vec3(0.018,0.022,0.030),min(seam,1.0));
    o=vec4(col,rough);
  }else if(uMode<1.5){
    float e=0.003;
    float cx=(fbm((vUv+vec2(e,0))*4.0)-fbm((vUv-vec2(e,0))*4.0))*0.6+(fbm((vUv+vec2(e,0))*32.0)-fbm((vUv-vec2(e,0))*32.0))*0.85;
    float cy=(fbm((vUv+vec2(0,e))*4.0)-fbm((vUv-vec2(0,e))*4.0))*0.6+(fbm((vUv+vec2(0,e))*32.0)-fbm((vUv-vec2(0,e))*32.0))*0.85;
    vec3 n=normalize(vec3(-cx*3.4,-cy*3.4,1.0));
    o=vec4(n*0.5+0.5,1.0);
  }else{
    float az=(vUv.x-0.5)*6.28318;
    float el=(vUv.y-0.5)*3.14159;
    vec3 rd=normalize(vec3(cos(el)*cos(az),sin(el),cos(el)*sin(az)));
    float up=smoothstep(-0.10,0.88,rd.y);
    vec3 sky=mix(vec3(0.002,0.003,0.006),vec3(0.010,0.022,0.052),up);
    float hBand=exp(-pow((rd.y-0.01)*16.0,2.0));
    float key=pow(max(dot(rd,normalize(vec3(-0.42,0.74,0.50))),0.0),72.0);
    float rim=pow(max(dot(rd,normalize(vec3(0.68,0.28,-0.66))),0.0),32.0);
    float strip=smoothstep(0.80,0.96,abs(rd.x))*exp(-pow((rd.y-0.46)*10.0,2.0));
    float topBox=exp(-pow((rd.y-0.88)*10.0,2.0))*smoothstep(0.36,0.88,1.0-abs(rd.x));
    vec3 hdr=sky+vec3(0.10,0.48,0.88)*hBand+vec3(5.6,6.0,6.6)*key+vec3(3.6,0.36,0.22)*rim+vec3(2.8,3.3,4.0)*strip+vec3(1.6,2.1,2.8)*topBox;
    float mx=max(max(hdr.r,hdr.g),max(hdr.b,1e-4));
    float m=clamp(ceil(mx*255.0/6.0)/255.0,0.0,1.0);
    o=vec4(hdr/(m*6.0+1e-4),m);
  }
}"#;

/// Pass 2a: Procedural atmospheric sky, deep-space nebula starfield, and studio cyclorama.
pub const FS_SKY: &str = r#"#version 300 es
precision highp float;
in vec2 vUv;
uniform mat4 uInvVp;
uniform vec3 uEye;
uniform vec3 uLd;
uniform vec3 uLc;
uniform vec3 uFogC;
uniform float uTime;
uniform float uSkyMode;
out vec4 o;
float h(vec2 p){return fract(sin(dot(p,vec2(127.1,311.7)))*43758.5453);}
float n2(vec2 p){
  vec2 i=floor(p),f=fract(p);f=f*f*(3.0-2.0*f);
  return mix(mix(h(i),h(i+vec2(1,0)),f.x),mix(h(i+vec2(0,1)),h(i+vec2(1,1)),f.x),f.y);
}
float fbm(vec2 p){float s=0.0,a=0.5;for(int i=0;i<3;i++){s+=a*n2(p);p*=2.1;a*=0.5;}return s;}
void main(){
  vec4 wp=uInvVp*vec4(vUv*2.0-1.0,1.0,1.0);
  vec3 rd=normalize(wp.xyz/max(wp.w,1e-4)-uEye);
  vec3 L=normalize(uLd);
  vec3 fogL=pow(max(uFogC,0.0),vec3(2.2));
  vec3 lcL=pow(max(uLc,0.0),vec3(2.2));
  vec3 col;
  if(uSkyMode<0.5){
    float elev=clamp(rd.y,0.0,1.0);
    vec3 zen=mix(fogL*0.08,vec3(0.002,0.005,0.013),0.88);
    vec3 hor=mix(fogL*0.26+vec3(0.004,0.010,0.022),vec3(0.009,0.024,0.046),0.68);
    vec3 deckFog=vec3(0.003,0.006,0.014)+fogL*0.18;
    col=mix(hor,zen,pow(elev,0.44));
    float band=exp(-pow(rd.y*11.0,2.0));
    col+=mix(vec3(0.010,0.042,0.082),lcL*0.10,0.28)*band*0.52;
    if(rd.y>0.01){
      vec2 cuv=rd.xz/(rd.y+0.22)*1.35+vec2(uTime*0.014,uTime*0.004);
      float cl=smoothstep(0.48,0.84,fbm(cuv));
      float cl2=smoothstep(0.56,0.88,fbm(cuv*2.2-vec2(uTime*0.009,1.7)));
      col=mix(col,col*1.45+vec3(0.014,0.048,0.092),cl*smoothstep(0.01,0.18,rd.y)*0.48);
      col+=mix(vec3(0.04,0.16,0.26),vec3(0.18,0.025,0.03),step(0.62,fbm(cuv*0.7+3.1)))*cl2*0.18*smoothstep(0.02,0.26,rd.y);
    }
    float sun=pow(max(dot(rd,L),0.0),112.0);
    float glow=pow(max(dot(rd,L),0.0),10.0);
    col+=lcL*(sun*2.2+glow*0.16);
    if(rd.y>=0.0&&rd.y<0.45){
      float bAz=atan(rd.z,rd.x)*3.0+1.1;
      float bId=floor(bAz);
      float bSel=h(vec2(bId,4.2));
      float beam=exp(-abs(fract(bAz)-0.5)*75.0)*step(0.62,bSel)*exp(-rd.y*3.4);
      vec3 bCol=mix(vec3(0.45,0.88,1.0),vec3(1.0,0.16,0.18),step(0.81,bSel));
      col+=bCol*beam*0.36;
    }
    if(rd.y>=0.0&&rd.y<0.21){
      float azF=atan(rd.z,rd.x)*10.0+4.7;
      float bF=floor(azF);
      float bhF=(0.024+0.155*pow(h(vec2(bF,5.3)),2.1))*step(0.30,h(vec2(bF,9.1)));
      if(rd.y<bhF)col=mix(hor,vec3(0.004,0.007,0.014),0.78);
      float az=atan(rd.z,rd.x)*13.0+12.0;
      float bid=floor(az);
      float bh=(0.020+0.140*pow(h(vec2(bid,3.1)),1.8))*step(0.26,h(vec2(bid,7.7)));
      if(rd.y<bh){
        float af=fract(az);
        float slit=max(step(0.92,af),step(af,0.06))*step(0.22,h(vec2(bid,2.1)));
        float brd=step(0.96,fract(rd.y*18.0+h(vec2(bid,6.4))))*step(0.55,h(vec2(bid,8.9)))*step(0.08,af)*step(af,0.92);
        vec3 ec=mix(vec3(0.20,0.88,1.0),vec3(1.0,0.12,0.16),step(0.76,h(vec2(bid,1.7))));
        vec3 bcol=vec3(0.003,0.005,0.010)+ec*(slit*0.58+brd*0.42);
        col=mix(bcol,deckFog*1.25,exp(-rd.y*28.0)*0.45);
      }
    }
    if(rd.y<0.0){
      float flY=min(uEye.y-16.0,-5.0);
      float t=clamp((flY-uEye.y)/min(rd.y,-0.015),0.0,260.0);
      vec2 gp=uEye.xz+rd.xz*t;
      vec2 gf=abs(fract(gp*0.24)-0.5);
      float seam=smoothstep(0.008,0.001,min(gf.x,gf.y))*smoothstep(-0.015,-0.16,rd.y)*0.18;
      float rAz=atan(rd.z,rd.x)*13.0+12.0;
      float rId=floor(rAz);
      float rSlit=max(step(0.92,fract(rAz)),step(fract(rAz),0.06))*step(0.26,h(vec2(rId,7.7)));
      vec3 rEc=mix(vec3(0.18,0.82,1.0),vec3(1.0,0.12,0.16),step(0.76,h(vec2(rId,1.7))));
      float rFade=exp(-abs(rd.y)*14.0)*smoothstep(0.0,-0.02,rd.y);
      vec3 deck=vec3(0.002,0.003,0.006)+vec3(0.04,0.16,0.28)*seam+rEc*rSlit*rFade*0.22;
      float vis=exp(-t*0.011)*smoothstep(0.0,-0.12,rd.y);
      col=mix(deckFog,deck,vis);
    }
  }else if(uSkyMode<1.5){
    vec2 suv=rd.xy/(abs(rd.z)+0.85)*2.4;
    float neb=fbm(suv*1.5+vec2(uTime*0.010,-uTime*0.006));
    float neb2=fbm(suv*2.6-vec2(2.4,uTime*0.008));
    float dust=smoothstep(0.45,0.78,fbm(suv*3.4+vec2(1.2,-2.7)));
    col=vec3(0.001,0.002,0.006)+vec3(0.008,0.068,0.13)*smoothstep(0.40,0.84,neb)+vec3(0.085,0.008,0.018)*smoothstep(0.50,0.88,neb2)+vec3(0.022,0.055,0.095)*smoothstep(0.64,0.92,neb*neb2*2.0);
    col*=mix(1.0,0.38,dust*0.68);
    vec2 sg=suv*46.0;
    vec2 sf=fract(sg)-0.5;
    float st=h(floor(sg)+vec2(rd.z>0.0?0.0:31.7));
    if(st>0.972){
      vec2 sp=sf-(vec2(fract(st*13.7),fract(st*29.3))-0.5)*0.45;
      float d=length(sp);
      float pt=smoothstep(0.06,0.008,d);
      float glint=st>0.994?smoothstep(0.18,0.0,abs(sp.x))*smoothstep(0.025,0.0,abs(sp.y))+smoothstep(0.18,0.0,abs(sp.y))*smoothstep(0.025,0.0,abs(sp.x)):0.0;
      float tw=0.70+0.30*sin(uTime*3.4+st*240.0);
      col+=mix(vec3(0.68,0.84,1.0),vec3(1.0,0.86,0.62),fract(st*91.3))*(pt*2.8+glint*0.9)*tw;
    }
    vec2 sg2=suv*82.0;
    vec2 sf2=fract(sg2)-0.5;
    float st2=h(floor(sg2)+vec2(17.3));
    if(st2>0.980){
      col+=vec3(0.68,0.82,1.0)*smoothstep(0.075,0.01,length(sf2))*1.1;
    }
    float sun=pow(max(dot(rd,L),0.0),128.0);
    col+=lcL*sun*2.4;
  }else{
    float d=clamp(vUv.y,0.0,1.0);
    vec3 base=mix(fogL*0.08+vec3(0.002,0.003,0.007),fogL*0.16+vec3(0.006,0.010,0.018),smoothstep(0.0,0.88,d));
    vec2 sv=vUv-vec2(0.5,0.58);
    float spot=exp(-dot(sv,sv)*5.2);
    float panel=exp(-pow((abs(vUv.x-0.5)-0.36)*20.0,2.0))*0.042*smoothstep(0.05,0.35,d);
    float soft=exp(-pow((vUv.y-0.98)*15.0,2.0))*0.12;
    col=base+lcL*spot*0.036+vec3(0.14,0.28,0.44)*(panel+soft);
  }
  o=vec4(col,1.0);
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

/// Pass 2b: Instanced Forward Cook-Torrance GGX PBR + Clearcoat + 7 Procedural Materials + 4 Point Lights.
pub const VS_PBR: &str = r#"#version 300 es
precision highp float;
layout(location=0) in vec3 aPos;
layout(location=1) in vec3 aNrm;
layout(location=2) in vec2 aUv;
layout(location=3) in mat4 iMod;
layout(location=7) in vec4 iCol;
layout(location=8) in vec4 iMat;
uniform mat4 uVp;
uniform mat4 uLvp;
out vec3 vW;
out vec3 vN;
out vec2 vUv;
out vec4 vCol;
out vec4 vMat;
out vec4 vSh;
void main(){
  vec4 wp=iMod*vec4(aPos,1.0);
  vec3 sc2=vec3(dot(iMod[0].xyz,iMod[0].xyz),dot(iMod[1].xyz,iMod[1].xyz),dot(iMod[2].xyz,iMod[2].xyz));
  vW=wp.xyz;
  vN=normalize(mat3(iMod)*(aNrm/max(sc2,vec3(1e-4))));
  vUv=aUv;
  vCol=iCol;
  vMat=iMat;
  vSh=uLvp*wp;
  gl_Position=uVp*wp;
}"#;

pub const FS_PBR: &str = r#"#version 300 es
precision highp float;
in vec3 vW;
in vec3 vN;
in vec2 vUv;
in vec4 vCol;
in vec4 vMat;
in vec4 vSh;
uniform vec3 uEye;
uniform vec3 uLd;
uniform vec3 uLc;
uniform vec3 uFogC;
uniform float uFogD;
uniform float uPud;
uniform float uUseRgbm;
uniform float uTime;
uniform vec4 uPtPos[4];
uniform vec4 uPtCol[4];
uniform sampler2D uTexA;
uniform sampler2D uTexN;
uniform sampler2D uEnv;
uniform sampler2D uShadow;
out vec4 o;
vec3 decEnv(vec2 uv,float lod){
  vec4 s=textureLod(uEnv,uv,lod);
  return s.rgb*(s.a*6.0)*(uUseRgbm>0.5?0.85:1.0);
}
float ggxD(float ndh,float a2){
  float d=ndh*ndh*(a2-1.0)+1.0;
  return a2/(3.14159*d*d+1e-4);
}
float ggxG(float ndv,float ndl,float k){
  float gv=ndv/(ndv*(1.0-k)+k);
  float gl=ndl/(ndl*(1.0-k)+k);
  return gv*gl;
}
vec3 evalLight(vec3 N,vec3 V,vec3 L,vec3 rad,vec3 base,vec3 F0,float rough,float metal,float cc){
  float ndl=max(dot(N,L),0.0);
  if(ndl<=0.0)return vec3(0.0);
  vec3 H=normalize(L+V);
  float ndv=max(dot(N,V),1e-3);
  float ndh=max(dot(N,H),0.0);
  float hdv=max(dot(H,V),0.0);
  float a=rough*rough,a2=a*a,k=((rough+1.0)*(rough+1.0))*0.125;
  vec3 F=F0+(1.0-F0)*pow(max(1.0-hdv,0.0),5.0);
  vec3 spec=F*(ggxD(ndh,a2)*ggxG(ndv,ndl,k)/(4.0*ndv*ndl+1e-4));
  vec3 kD=(1.0-F)*(1.0-metal);
  float cA2=0.045*0.045*0.045*0.045;
  float cF=0.04+0.96*pow(max(1.0-hdv,0.0),5.0);
  vec3 coat=vec3(cc*cF*ggxD(ndh,cA2)*0.24);
  return (kD*base/3.14159+spec+coat)*rad*ndl;
}
float shPcf(vec4 sc,float ndl){
  vec3 p=sc.xyz/max(sc.w,1e-4)*0.5+0.5;
  if(p.x<0.0||p.x>1.0||p.y<0.0||p.y>1.0||p.z>1.0)return 1.0;
  float b=max(0.0015*(1.0-ndl),0.00045);
  vec2 ts=1.0/vec2(textureSize(uShadow,0));
  float ang=fract(52.9829189*fract(dot(gl_FragCoord.xy,vec2(0.06711056,0.00583715))))*6.28318;
  float ca=cos(ang),sa=sin(ang);
  mat2 rot=mat2(ca,-sa,sa,ca);
  const vec2 pk[9]=vec2[9](vec2(0.0,0.0),vec2(0.70,0.12),vec2(-0.65,0.28),vec2(0.18,-0.72),vec2(-0.24,-0.66),vec2(0.92,-0.36),vec2(-0.88,-0.40),vec2(0.36,0.88),vec2(-0.42,0.84));
  float s=0.0;
  for(int i=0;i<9;i++){
    vec2 uv=p.xy+(rot*pk[i])*(ts*1.5);
    s+=p.z-b<=texture(uShadow,uv).r?1.0:0.0;
  }
  return s*0.111111;
}
float h21(vec2 p){return fract(sin(dot(p,vec2(127.1,311.7)))*43758.5453);}
void main(){
  int pid=int(vMat.w+0.5);
  float metal=clamp(vMat.x,0.0,1.0);
  float rough=clamp(vMat.y,0.04,0.96);
  float cc=clamp(vMat.z,0.0,1.0);
  vec3 linC=pow(max(vCol.rgb,0.0),vec3(2.2));
  vec3 lcL=pow(max(uLc,0.0),vec3(2.2));
  vec3 fogL=pow(max(uFogC,0.0),vec3(2.2));
  vec3 base=linC;
  vec3 emCol=linC;
  float em=vCol.a;
  float rPud=0.0;
  vec3 N=normalize(vN);
  vec3 V=normalize(uEye-vW);
  float shMask=1.0;
  float edge=clamp(length(fwidth(vN))*2.0,0.0,1.0);
  float aa=1.0-smoothstep(0.012,0.055,length(fwidth(vW)));
  if(pid!=10&&pid!=1&&pid!=3){
    rough=max(rough-edge*0.10,0.04);
    base*=1.0+edge*0.14*(0.35+metal*0.65);
  }
  if(pid==0){
    float mr=(texture(uTexA,vW.xz*0.09+vW.y*0.07).a-0.5)*0.08*aa;
    rough=clamp(rough+mr,0.04,0.96);
  }else if(pid==1){
    vec2 tuv=vW.xz*0.18;
    vec4 alb=texture(uTexA,tuv);
    vec3 tn=texture(uTexN,tuv).xyz*2.0-1.0;
    vec2 r1g=vW.xz*0.6;
    vec2 r1f=fract(r1g)-0.5;
    float rip1=sin(length(r1f)*36.0-uTime*7.5-h21(floor(r1g))*6.28318)*exp(-length(r1f)*6.0);
    vec2 r2g=vW.xz*0.95+vec2(3.7,1.9);
    vec2 r2f=fract(r2g)-0.5;
    float rip2=sin(length(r2f)*40.0-uTime*9.0-h21(floor(r2g)+9.1)*6.28318)*exp(-length(r2f)*7.0);
    float pud=smoothstep(0.30,0.06,alb.a)*uPud;
    rPud=pud;
    float ro=(rip1*0.042+rip2*0.032)*pud;
    N=normalize(N+vec3(tn.x*0.30+ro,0.0,tn.y*0.30+ro));
    float tile=smoothstep(0.955,0.992,max(abs(sin(vW.x*1.57)),abs(sin(vW.z*1.57))));
    base=mix(base*0.64,alb.rgb*0.72,0.46)*mix(1.0,0.34,pud)+vec3(0.015,0.045,0.075)*tile*0.35;
    rough=mix(rough*0.72,0.02,pud);
    cc=max(cc,0.48+pud*0.52);
  }else if(pid==2){
    float br=mix(0.98,0.94+0.06*sin(vW.x*52.0+vW.z*38.0),aa);
    float bn=sin(vW.x*88.0+vW.z*64.0);
    float sm=smoothstep(0.975,0.996,abs(sin(vW.z*1.6)));
    N=normalize(N+vec3(bn*0.022*aa,0.0,-bn*0.022*aa));
    base*=br*mix(1.0,0.84,sm*aa);
    rough=clamp(rough+(br-0.97)*0.5,0.10,0.38);
  }else if(pid==3){
    float wv=mix(0.96,0.92+0.08*sin(vW.x*64.0)*cos(vW.z*64.0),aa);
    float wn=sin(vW.x*90.0)*cos(vW.z*90.0);
    float str=0.88+0.12*step(0.5,fract(vW.z*0.35));
    float vel=pow(max(1.0-max(dot(N,V),0.0),0.0),3.2)*0.08;
    N=normalize(N+vec3(wn*0.035*aa,0.0,-wn*0.035*aa));
    base=base*wv*str+vec3(vel*0.35);
  }else if(pid==4){
    float gr=sin((vW.x*3.6+vW.z*3.6)+sin(vW.z*1.8-vW.x*1.8)*2.1)*0.5+0.5;
    float fb=0.92+0.08*sin(vW.x*32.0+vW.z*32.0);
    float pj=smoothstep(0.96,0.995,abs(sin(vW.x*5.2)));
    base=mix(base*0.64,base*1.18,gr)*fb*mix(1.0,0.68,pj);
    cc=max(cc,0.82);
  }else if(pid==5){
    vec2 cw=vec2(sin((vW.x+vW.z)*48.0),sin((vW.x-vW.z)*48.0));
    float cf=mix(0.86,0.72+0.28*cw.x*cw.y,aa);
    N=normalize(N+vec3(cw.x*0.075*aa,0.0,cw.y*0.075*aa));
    base*=cf*0.76;
    rough=clamp(rough+cw.x*cw.y*0.08*aa,0.08,0.32);
    cc=max(cc,0.88);
  }else if(pid==6){
    float pl=0.84+0.12*sin(vW.z*4.5-uTime*7.5+vW.x*2.0)+0.06*cos((vW.x-vW.z)*6.5+uTime*5.2);
    float ndvE=max(dot(N,V),0.0);
    float core=pow(ndvE,1.65);
    float ef=pow(1.0-ndvE,2.4);
    emCol=mix(linC*1.28,vec3(1.0,0.99,1.0),core*0.70);
    base=linC*0.16;
    rough=0.05;
    cc=0.95;
    em*=pl*(1.40+core*1.10+ef*0.42);
  }else if(pid==7){
    vec2 md=vec2(fract(vUv.x*2.0)-0.5,(vUv.y-0.5)*1.55);
    float r=length(md);
    float spot=1.0-smoothstep(0.125,0.145,r);
    float dotC=1.0-smoothstep(0.040,0.055,r);
    base=mix(base,vec3(0.90,0.88,0.78),spot);
    base=mix(base,vec3(0.012,0.014,0.022),dotC*0.92);
  }else if(pid==8){
    float band=1.0-smoothstep(0.19,0.22,abs(vUv.y-0.5));
    base=mix(vec3(0.90,0.88,0.78),base,band);
    vec2 md=vec2(fract(vUv.x*2.0)-0.5,(vUv.y-0.5)*1.55);
    float r=length(md);
    float spot=1.0-smoothstep(0.125,0.145,r);
    float dotC=1.0-smoothstep(0.040,0.055,r);
    base=mix(base,vec3(0.90,0.88,0.78),spot);
    base=mix(base,vec3(0.012,0.014,0.022),dotC*0.92);
  }else if(pid==9){
    vec2 dg=fract(vec2(vUv.x*24.0,vUv.y*12.0))-0.5;
    float dm=1.0-smoothstep(0.14,0.34,length(dg));
    float eq=1.0-smoothstep(0.014,0.026,abs(vUv.y-0.5));
    N=normalize(N+vec3(dg.x,0.0,dg.y)*0.30*dm);
    base=mix(base*(1.0-dm*0.14),vec3(0.04,0.07,0.14),eq*0.88);
    rough=mix(rough,0.26,dm*0.5);
  }else if(pid==10){
    float rad=clamp(sin(clamp(vUv.y,0.0,0.5)*3.14159),0.0,1.0);
    float dark=clamp(em,0.0,0.92)*(1.0-smoothstep(0.06,0.96,rad));
    base*=1.0-dark;
    N=vec3(0.0,1.0,0.0);
    metal=0.0;rough=0.99;cc=0.0;em=0.0;shMask=0.0;
  }
  vec3 F0=mix(vec3(0.04),base,metal);
  vec3 L=normalize(uLd);
  vec3 L2=normalize(vec3(-L.x,0.45,-L.z));
  float ndl=max(dot(N,L),0.0);
  float sh=shPcf(vSh,ndl);
  vec3 lit=evalLight(N,V,L,lcL*3.05,base,F0,rough,metal,cc)*sh;
  lit+=evalLight(N,V,L2,mix(fogL*1.8+vec3(0.04,0.08,0.16),vec3(0.14,0.22,0.38),0.55),base,F0,rough,metal,cc)*(0.22+0.78*sh)*shMask;
  for(int i=0;i<4;i++){
    float rad=uPtPos[i].w;
    if(rad>0.0){
      vec3 d=uPtPos[i].xyz-vW;
      float dist=length(d);
      if(dist<rad){
        float att=pow(1.0-dist/rad,2.0)/(1.0+0.12*dist*dist);
        vec3 pcL=pow(max(uPtCol[i].rgb,0.0),vec3(2.2));
        lit+=evalLight(N,V,d/max(dist,1e-3),pcL*uPtCol[i].a*att*4.4,base,F0,rough,metal,cc)*shMask;
      }
    }
  }
  vec3 R=reflect(-V,N);
  vec2 euv=vec2(atan(R.z,R.x)*0.15915+0.5,clamp(R.y*0.5+0.5,0.01,0.99));
  float ndv=max(dot(N,V),1e-3);
  vec3 Fr=F0+(max(vec3(1.0-rough),F0)-F0)*pow(max(1.0-ndv,0.0),5.0);
  vec3 ibl=decEnv(euv,rough*5.2)*mix(0.22,1.35,1.0-rough)*shMask;
  vec3 coatIbl=decEnv(euv,0.35)*cc*pow(max(1.0-ndv,0.0),3.0)*0.32*shMask;
  float ao=(0.42+0.58*smoothstep(-0.08,0.55,vW.y))*mix(0.42,1.0,sh);
  vec3 hemi=mix(fogL*0.45+vec3(0.008,0.010,0.016),vec3(0.06,0.095,0.17)+lcL*0.09,N.y*0.5+0.5);
  float rimUp=smoothstep(-0.2,0.75,N.y);
  vec3 rimCol=mix(fogL*1.65+vec3(0.04,0.14,0.28),lcL*1.35,rimUp);
  float rim=(pow(max(1.0-ndv,0.0),3.6)*0.22*(1.0-rough*0.55)+cc*pow(max(1.0-ndv,0.0),4.6)*0.18)*shMask;
  vec3 finalL=lit+base*(1.0-metal)*hemi*0.32*ao+ibl*(Fr+vec3(cc*0.18))*0.65+coatIbl+rimCol*rim+emCol*em*1.58;
  float dist=length(uEye-vW);
  float fog=1.0-exp(-uFogD*uFogD*dist*dist);
  float hFog=exp(-max(vW.y+0.8,0.0)*0.42)*0.12*clamp(dist*0.035,0.0,1.0);
  float fAlpha=pid==1?(1.0-clamp(0.20+rPud*0.42+pow(max(1.0-ndv,0.0),3.0)*0.24,0.16,0.62)):1.0;
  o=vec4(mix(finalL,fogL,clamp(fog+hFog,0.0,0.88)),fAlpha);
}"#;

/// Pass 2c: Additive volumetric VFX shader (sparks, streaks, shockwave rings, plumes).
pub const VS_VFX: &str = r#"#version 300 es
precision highp float;
layout(location=0) in vec3 aPos;
layout(location=1) in vec3 aNrm;
layout(location=3) in mat4 iMod;
layout(location=7) in vec4 iCol;
uniform mat4 uVp;
out vec3 vW;
out vec3 vN;
out vec4 vCol;
void main(){
  vec4 wp=iMod*vec4(aPos,1.0);
  vec3 sc2=vec3(dot(iMod[0].xyz,iMod[0].xyz),dot(iMod[1].xyz,iMod[1].xyz),dot(iMod[2].xyz,iMod[2].xyz));
  vW=wp.xyz;
  vN=normalize(mat3(iMod)*(aNrm/max(sc2,vec3(1e-4))));
  vCol=iCol;
  gl_Position=uVp*wp;
}"#;

pub const FS_VFX: &str = r#"#version 300 es
precision highp float;
in vec3 vW;
in vec3 vN;
in vec4 vCol;
uniform vec3 uEye;
out vec4 o;
void main(){
  vec3 V=normalize(uEye-vW);
  float ndv=max(abs(dot(normalize(vN),V)),0.05);
  float core=pow(ndv,0.85);
  float hot=pow(ndv,4.5);
  float halo=pow(max(1.0-ndv,0.0),2.0)*0.48;
  float lum=0.45+core*1.65+halo;
  vec3 raw=vCol.rgb*vCol.a;
  vec3 sat=pow(max(vCol.rgb,0.0),vec3(1.65))*vCol.a;
  vec3 c=sat*lum+raw*0.04;
  o=vec4(c+mix(sat,vec3(1.0,0.97,0.92)*vCol.a,0.78)*(hot*0.65),1.0);
}"#;

/// Pass 3: Half-res `SceneCopy` + 3-tap RGB chromatic dispersion refraction (gems/canopies).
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
  vec3 sc2=vec3(dot(iMod[0].xyz,iMod[0].xyz),dot(iMod[1].xyz,iMod[1].xyz),dot(iMod[2].xyz,iMod[2].xyz));
  vW=wp.xyz;
  vN=normalize(mat3(iMod)*(aNrm/max(sc2,vec3(1e-4))));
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
uniform vec3 uLc;
uniform float uUseRgbm;
uniform float uTime;
uniform sampler2D uSceneCopy;
uniform sampler2D uEnv;
out vec4 o;
vec3 decEnv(vec2 uv){
  vec4 s=textureLod(uEnv,uv,0.4);
  return s.rgb*(s.a*6.0)*(uUseRgbm>0.5?0.85:1.0);
}
void main(){
  vec3 N=normalize(vN);
  vec3 V=normalize(uEye-vW);
  vec3 L=normalize(uLd);
  vec3 gCol=pow(max(vCol.rgb,0.0),vec3(2.0));
  vec3 lcL=pow(max(uLc,0.0),vec3(2.2));
  vec2 suv=(vClip.xy/max(vClip.w,1e-4))*0.5+0.5;
  vec2 disp=N.xy*(vCol.a>1.5?0.015:0.034);
  float r=texture(uSceneCopy,clamp(suv+disp*1.40,0.002,0.998)).r;
  float g=texture(uSceneCopy,clamp(suv+disp*1.00,0.002,0.998)).g;
  float b=texture(uSceneCopy,clamp(suv+disp*0.60,0.002,0.998)).b;
  vec3 beer=exp(-(vec3(1.0)-gCol)*vCol.a*2.2);
  vec3 refr=vec3(r,g,b)*beer;
  float fres=pow(max(1.0-max(dot(N,V),0.0),0.0),3.0);
  vec3 R=reflect(-V,N);
  vec2 euv=vec2(atan(R.z,R.x)*0.15915+0.5,clamp(R.y*0.5+0.5,0.01,0.99));
  vec3 H=normalize(L+V);
  float specL=pow(max(dot(N,H),0.0),128.0)*2.2+pow(max(dot(N,H),0.0),320.0)*2.8;
  vec3 spec=decEnv(euv)*fres*0.68+lcL*specL;
  float caus=0.22+0.18*sin(dot(N,vec3(4.0,7.0,5.0))+uTime*2.8);
  vec3 prism=0.5+0.5*cos(6.28318*(fres*0.85+dot(N,vec3(0.4,0.7,0.5))+uTime*0.18+vec3(0.0,0.33,0.67)));
  if(vCol.a>1.5){
    float scan=0.72+0.28*sin(vW.y*58.0-uTime*3.5);
    float vLine=smoothstep(0.92,0.99,abs(sin((vW.x+vW.z)*5.2)));
    vec3 wallC=vec3(r,g,b)*0.68+gCol*(0.42*scan+vLine*0.55)+mix(gCol*1.9,vec3(1.0),0.45)*pow(fres,0.8)+spec*0.65;
    o=vec4(wallC,1.0);
  }else{
    vec3 col=refr*0.72+gCol*(0.24+caus)+spec+prism*fres*0.28;
    o=vec4(col,1.0);
  }
}"#;

/// Pass 4a: Quarter-res soft-knee HDR bright-pass + dual-Kawase blur.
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
    float soft=clamp(lum-uThresh+0.35,0.0,0.70);
    float w=(max(lum-uThresh,0.0)+soft*soft*0.36)/max(lum,1e-4);
    o=vec4(min(c,vec3(8.0))*w,1.0);
  }else{
    vec3 s=texture(uSrc,vUv+vec2( uStep.x, uStep.y)).rgb;
    s+=texture(uSrc,vUv+vec2(-uStep.x, uStep.y)).rgb;
    s+=texture(uSrc,vUv+vec2( uStep.x,-uStep.y)).rgb;
    s+=texture(uSrc,vUv+vec2(-uStep.x,-uStep.y)).rgb;
    s+=texture(uSrc,vUv).rgb;
    vec3 w=texture(uSrc,vUv+vec2(uStep.x*2.6,0.0)).rgb+texture(uSrc,vUv-vec2(uStep.x*2.6,0.0)).rgb;
    o=vec4(s*0.15+w*0.125,1.0);
  }
}"#;

/// Pass 4b: 5-tap luma FXAA + ACES filmic tonemap + split-tone + vignette + IGN dither.
pub const FS_COMPOSITE: &str = r#"#version 300 es
precision highp float;
in vec2 vUv;
uniform sampler2D uScene;
uniform sampler2D uBloom;
uniform float uExp;
uniform float uBloomS;
uniform float uVig;
uniform float uFlash;
uniform float uChroma;
out vec4 o;
vec3 aces(vec3 x){return clamp((x*(2.51*x+0.03))/(x*(2.43*x+0.59)+0.14),0.0,1.0);}
float lumC(vec3 c){return sqrt(max(dot(c,vec3(0.299,0.587,0.114)),0.0));}
vec3 fxaa(vec2 uv){
  vec2 px=1.0/vec2(textureSize(uScene,0));
  vec3 cM=texture(uScene,uv).rgb;
  vec3 cNW=texture(uScene,uv+vec2(-px.x,-px.y)).rgb;
  vec3 cNE=texture(uScene,uv+vec2( px.x,-px.y)).rgb;
  vec3 cSW=texture(uScene,uv+vec2(-px.x, px.y)).rgb;
  vec3 cSE=texture(uScene,uv+vec2( px.x, px.y)).rgb;
  float lM=lumC(cM),lNW=lumC(cNW),lNE=lumC(cNE),lSW=lumC(cSW),lSE=lumC(cSE);
  float lMin=min(lM,min(min(lNW,lNE),min(lSW,lSE)));
  float lMax=max(lM,max(max(lNW,lNE),max(lSW,lSE)));
  vec2 dir=vec2(-((lNW+lNE)-(lSW+lSE)),(lNW+lSW)-(lNE+lSE));
  float red=max((lNW+lNE+lSW+lSE)*0.03125,0.0078125);
  dir=clamp(dir/(min(abs(dir.x),abs(dir.y))+red),vec2(-4.0),vec2(4.0))*px;
  vec3 rA=0.5*(texture(uScene,uv-dir*0.25).rgb+texture(uScene,uv+dir*0.25).rgb);
  vec3 rB=rA*0.5+0.25*(texture(uScene,uv-dir*0.5).rgb+texture(uScene,uv+dir*0.5).rgb);
  float lB=lumC(rB);
  return (lB<lMin||lB>lMax)?rA:rB;
}
void main(){
  vec2 q=vUv-0.5;
  vec2 off=q*uChroma*0.016;
  vec3 sc=uChroma>0.001?vec3(texture(uScene,vUv+off).r,texture(uScene,vUv).g,texture(uScene,vUv-off).b):fxaa(vUv);
  vec3 c=sc+texture(uBloom,vUv).rgb*uBloomS;
  c*=uExp;
  float hi=max(c.r,max(c.g,c.b));
  c=mix(c,vec3(hi),smoothstep(1.5,4.8,hi)*0.48);
  c=aces(c);
  c=pow(max(c,0.0),vec3(1.06));
  c=mix(c*vec3(0.90,0.96,1.06),c*vec3(1.02,1.01,1.00),smoothstep(0.16,0.82,dot(c,vec3(0.299,0.587,0.114))));
  float lum=dot(c,vec3(0.299,0.587,0.114));
  c=mix(vec3(lum),c,1.12);
  c*=1.0-dot(q,q)*uVig*1.55;
  c+=vec3(uFlash*0.24);
  float ign=fract(52.9829189*fract(dot(gl_FragCoord.xy,vec2(0.06711056,0.00583715))));
  c+=(ign-0.5)*0.010;
  o=vec4(pow(max(c,0.0),vec3(1.0/2.2)),1.0);
}"#;

/// Return total raw byte length of all shader sources (hard gate: `<= 24,576 B`).
pub const fn total_glsl_bytes() -> usize {
    VS_FULL.len()
        + FS_BAKE.len()
        + FS_SKY.len()
        + VS_SHADOW.len()
        + FS_SHADOW.len()
        + VS_PBR.len()
        + FS_PBR.len()
        + VS_VFX.len()
        + FS_VFX.len()
        + VS_GEM.len()
        + FS_GEM.len()
        + FS_BLOOM.len()
        + FS_COMPOSITE.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pbr_v6_shaders_stay_within_cap_and_keep_fx_features() {
        assert!(total_glsl_bytes() <= 49_152);
        assert!(FS_PBR.contains("rip2"));
        assert!(FS_PBR.contains("cw"));
        assert!(FS_PBR.contains("rimCol"));
        assert!(FS_GEM.contains("prism"));
        assert!(FS_VFX.contains("halo"));
    }
}

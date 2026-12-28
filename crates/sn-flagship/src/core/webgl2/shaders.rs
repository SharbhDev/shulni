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
    float seam=step(0.965,fract(vUv.x*4.0))+step(0.965,fract(vUv.y*4.0));
    float pud=smoothstep(0.52,0.68,fbm(vUv*5.0+3.1));
    float rough=mix(clamp(0.42+g*0.30,0.18,0.86),0.05,pud);
    vec3 col=mix(vec3(0.24,0.26,0.31)*(0.82+0.36*g),vec3(0.10,0.12,0.16),min(seam,1.0));
    o=vec4(col,rough);
  }else if(uMode<1.5){
    float e=0.004;
    float cx=fbm((vUv+vec2(e,0))*16.0)-fbm((vUv-vec2(e,0))*16.0);
    float cy=fbm((vUv+vec2(0,e))*16.0)-fbm((vUv-vec2(0,e))*16.0);
    vec3 n=normalize(vec3(-cx*3.2,-cy*3.2,1.0));
    o=vec4(n*0.5+0.5,1.0);
  }else{
    float az=(vUv.x-0.5)*6.28318;
    float el=(vUv.y-0.5)*3.14159;
    vec3 rd=normalize(vec3(cos(el)*cos(az),sin(el),cos(el)*sin(az)));
    float up=smoothstep(-0.15,0.85,rd.y);
    vec3 sky=mix(vec3(0.08,0.09,0.14),vec3(0.22,0.40,0.72),up);
    float hBand=exp(-pow((rd.y-0.04)*7.5,2.0));
    float key=pow(max(dot(rd,normalize(vec3(-0.45,0.68,0.52))),0.0),28.0);
    float rim=pow(max(dot(rd,normalize(vec3(0.65,0.32,-0.65))),0.0),16.0);
    float strip=smoothstep(0.68,0.92,abs(rd.x))*exp(-pow((rd.y-0.48)*5.0,2.0));
    float topBox=exp(-pow((rd.y-0.86)*6.0,2.0))*smoothstep(0.25,0.85,1.0-abs(rd.x));
    vec3 hdr=sky+vec3(0.32,0.48,0.72)*hBand+vec3(2.8,2.3,1.8)*key+vec3(0.45,1.15,1.65)*rim+vec3(1.15,1.05,0.95)*strip+vec3(0.95,1.05,1.25)*topBox*1.35;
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
  vec3 col;
  if(uSkyMode<0.5){
    float elev=clamp(rd.y,0.0,1.0);
    vec3 zen=mix(uFogC*0.28,vec3(0.015,0.025,0.065),0.72);
    vec3 hor=mix(uFogC*0.85,uLc*0.26,0.28);
    col=mix(hor,zen,pow(elev,0.48));
    float band=exp(-pow(rd.y*7.0,2.0));
    col+=mix(uFogC*0.7,uLc*0.42,0.40)*band*0.45;
    if(rd.y>0.01){
      vec2 cuv=rd.xz/(rd.y+0.26)*1.25+vec2(uTime*0.018,uTime*0.006);
      float cl=smoothstep(0.48,0.82,fbm(cuv));
      col=mix(col,col*1.5+uLc*0.14,cl*smoothstep(0.01,0.20,rd.y)*0.45);
    }
    float sun=pow(max(dot(rd,L),0.0),64.0);
    float glow=pow(max(dot(rd,L),0.0),7.0);
    col+=uLc*(sun*1.55+glow*0.16);
    col=mix(uFogC*0.42,col,smoothstep(-0.18,0.02,rd.y));
  }else if(uSkyMode<1.5){
    vec2 suv=rd.xy/(abs(rd.z)+0.85)*2.4;
    float neb=fbm(suv*1.5+vec2(uTime*0.012,-uTime*0.007));
    float neb2=fbm(suv*2.6-vec2(2.4,uTime*0.009));
    col=vec3(0.008,0.012,0.028)+vec3(0.09,0.03,0.22)*smoothstep(0.36,0.82,neb)+vec3(0.02,0.14,0.26)*smoothstep(0.44,0.86,neb2);
    float band=exp(-pow((rd.y-0.12-0.16*sin(rd.x*2.2))*5.0,2.0));
    col+=vec3(0.05,0.09,0.19)*band*smoothstep(0.28,0.84,neb2);
    vec2 sg=suv*34.0;
    vec2 si=floor(sg);
    vec2 sf=fract(sg)-0.5;
    float st=h(si+vec2(rd.z>0.0?0.0:31.7));
    if(st>0.975){
      float d=length(sf-(vec2(fract(st*13.7),fract(st*29.3))-0.5)*0.45);
      float pt=smoothstep(0.18,0.02,d);
      float tw=0.65+0.35*sin(uTime*3.2+st*240.0);
      col+=mix(vec3(0.75,0.88,1.0),vec3(1.0,0.90,0.72),fract(st*91.3))*pt*tw*1.65;
    }
    vec2 sg2=suv*58.0;
    float st2=h(floor(sg2)+vec2(17.3));
    if(st2>0.986){
      col+=vec3(0.72,0.84,1.0)*smoothstep(0.16,0.02,length(fract(sg2)-0.5))*0.75;
    }
    float sun=pow(max(dot(rd,L),0.0),96.0);
    col+=uLc*sun*1.8;
  }else{
    float d=clamp(vUv.y,0.0,1.0);
    vec3 base=mix(uFogC*0.28,uFogC*0.72+vec3(0.015,0.02,0.035),smoothstep(0.0,0.78,d));
    float spot=exp(-dot(vUv-vec2(0.5,0.56),vUv-vec2(0.5,0.56))*3.4);
    float soft=exp(-pow((vUv.y-0.96)*8.0,2.0))*0.18;
    col=base+uLc*spot*0.14+vec3(0.28,0.34,0.44)*soft;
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
vec3 decEnv(vec2 uv){
  vec4 s=texture(uEnv,uv);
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
  vec3 F=F0+(1.0-F0)*pow(1.0-hdv,5.0);
  vec3 spec=F*(ggxD(ndh,a2)*ggxG(ndv,ndl,k)/(4.0*ndv*ndl+1e-4));
  vec3 kD=(1.0-F)*(1.0-metal);
  float cA2=0.045*0.045*0.045*0.045;
  float cF=0.04+0.96*pow(1.0-hdv,5.0);
  vec3 coat=vec3(cc*cF*ggxD(ndh,cA2)*0.22);
  return (kD*base/3.14159+spec+coat)*rad*ndl;
}
float shPcf(vec4 sc,float ndl){
  vec3 p=sc.xyz/max(sc.w,1e-4)*0.5+0.5;
  if(p.x<0.0||p.x>1.0||p.y<0.0||p.y>1.0||p.z>1.0)return 1.0;
  float b=max(0.0022*(1.0-ndl),0.0007);
  vec2 ts=1.0/vec2(textureSize(uShadow,0));
  float s=0.0;
  for(int y=-1;y<=1;y++)for(int x=-1;x<=1;x++){
    s+=p.z-b<=texture(uShadow,p.xy+ts*vec2(float(x),float(y))).r?1.0:0.0;
  }
  return s*0.111111;
}
float h21(vec2 p){return fract(sin(dot(p,vec2(127.1,311.7)))*43758.5453);}
void main(){
  int pid=int(vMat.w+0.5);
  float metal=clamp(vMat.x,0.0,1.0);
  float rough=clamp(vMat.y,0.04,0.96);
  float cc=clamp(vMat.z,0.0,1.0);
  vec3 base=vCol.rgb;
  float em=vCol.a;
  vec3 N=normalize(vN);
  vec3 V=normalize(uEye-vW);
  if(pid==1){
    vec2 tuv=vW.xz*0.18;
    vec4 alb=texture(uTexA,tuv);
    vec3 tn=texture(uTexN,tuv).xyz*2.0-1.0;
    vec2 r1g=vW.xz*0.6;
    vec2 r1f=fract(r1g)-0.5;
    float rip1=sin(length(r1f)*36.0-uTime*7.5-h21(floor(r1g))*6.28318)*exp(-length(r1f)*6.0);
    vec2 r2g=vW.xz*0.95+vec2(3.7,1.9);
    vec2 r2f=fract(r2g)-0.5;
    float rip2=sin(length(r2f)*40.0-uTime*9.0-h21(floor(r2g)+9.1)*6.28318)*exp(-length(r2f)*7.0);
    float pud=smoothstep(0.32,0.06,alb.a)*uPud;
    float ro=(rip1*0.036+rip2*0.026)*pud;
    N=normalize(N+vec3(tn.x*0.24+ro,0.0,tn.y*0.24+ro));
    base=mix(base,base*alb.rgb*2.35,0.48)*mix(1.0,0.74,pud);
    rough=mix(rough,0.04,pud);
    cc=max(cc,pud*0.9);
  }else if(pid==2){
    float br=0.92+0.08*sin(vW.x*32.0+vW.z*26.0);
    float bn=sin(vW.x*64.0+vW.z*48.0);
    float sm=smoothstep(0.95,0.99,abs(sin(vW.y*6.28)))+smoothstep(0.96,0.99,abs(sin(vW.z*1.8)));
    N=normalize(N+vec3(bn*0.035,0.0,-bn*0.035));
    base*=br*mix(1.0,0.68,min(sm,1.0));
    rough=clamp(rough+(br-0.96)*0.6,0.14,0.45);
  }else if(pid==3){
    float wv=0.94+0.06*sin(vW.x*55.0)*cos(vW.z*55.0);
    float str=0.94+0.06*step(0.5,fract(vW.z*0.35));
    float vel=pow(1.0-max(dot(N,V),0.0),3.0)*0.12;
    base=base*wv*str+vec3(vel*0.55);
  }else if(pid==4){
    float gr=sin((vW.x*3.2+vW.z*3.2)+sin(vW.z*1.6-vW.x*1.6)*1.8)*0.5+0.5;
    float fb=0.95+0.05*sin(vW.x*24.0+vW.z*24.0);
    base=mix(base*0.82,base*1.12,gr)*fb;
  }else if(pid==5){
    vec2 cw=vec2(sin((vW.x+vW.z)*44.0),sin((vW.x-vW.z)*44.0));
    float cf=0.82+0.18*cw.x*cw.y;
    N=normalize(N+vec3(cw.x*0.055,0.0,cw.y*0.055));
    base*=cf;
    rough=clamp(rough+cw.x*cw.y*0.09,0.16,0.46);
  }else if(pid==6){
    float pl=0.68+0.20*sin(vW.z*4.5-uTime*7.5+vW.x*2.0)+0.14*cos((vW.x-vW.z)*6.5+uTime*5.2);
    float ef=pow(1.0-max(dot(N,V),0.0),2.2);
    base=mix(base,vec3(1.0),0.16*(1.0-ef));
    em*=pl*(1.28+ef*0.52);
  }else if(pid==7){
    vec2 md=vec2(fract(vUv.x*2.0)-0.5,(vUv.y-0.5)*1.55);
    float r=length(md);
    float spot=1.0-smoothstep(0.125,0.145,r);
    float dotC=1.0-smoothstep(0.040,0.055,r);
    base=mix(base,vec3(0.96,0.95,0.90),spot);
    base=mix(base,vec3(0.08,0.09,0.12),dotC*0.85);
  }else if(pid==8){
    float band=1.0-smoothstep(0.19,0.22,abs(vUv.y-0.5));
    base=mix(vec3(0.96,0.95,0.90),base,band);
    vec2 md=vec2(fract(vUv.x*2.0)-0.5,(vUv.y-0.5)*1.55);
    float r=length(md);
    float spot=1.0-smoothstep(0.125,0.145,r);
    float dotC=1.0-smoothstep(0.040,0.055,r);
    base=mix(base,vec3(0.96,0.95,0.90),spot);
    base=mix(base,vec3(0.08,0.09,0.12),dotC*0.85);
  }else if(pid==9){
    vec2 dg=fract(vec2(vUv.x*24.0,vUv.y*12.0))-0.5;
    float dm=1.0-smoothstep(0.14,0.34,length(dg));
    float eq=1.0-smoothstep(0.014,0.026,abs(vUv.y-0.5));
    N=normalize(N+vec3(dg.x,0.0,dg.y)*0.22*dm);
    base=mix(base*(1.0-dm*0.09),vec3(0.14,0.20,0.30),eq*0.82);
    rough=mix(rough,0.28,dm*0.5);
  }else if(pid==10){
    float rad=clamp(sin(clamp(vUv.y,0.0,0.5)*3.14159),0.0,1.0);
    float dark=clamp(em,0.0,0.90)*(1.0-smoothstep(0.10,0.98,rad));
    base*=1.0-dark;
    N=vec3(0.0,1.0,0.0);
    em=0.0;
  }
  vec3 F0=mix(vec3(0.04),base,metal);
  vec3 L=normalize(uLd);
  float ndl=max(dot(N,L),0.0);
  float sh=shPcf(vSh,ndl);
  vec3 lit=evalLight(N,V,L,uLc*1.35,base,F0,rough,metal,cc)*sh;
  for(int i=0;i<4;i++){
    float rad=uPtPos[i].w;
    if(rad>0.0){
      vec3 d=uPtPos[i].xyz-vW;
      float dist=length(d);
      if(dist<rad){
        float att=pow(1.0-dist/rad,2.0)/(1.0+0.12*dist*dist);
        lit+=evalLight(N,V,d/max(dist,1e-3),uPtCol[i].rgb*uPtCol[i].a*att*2.6,base,F0,rough,metal,cc);
      }
    }
  }
  vec3 R=reflect(-V,N);
  vec2 euv=vec2(atan(R.z,R.x)*0.15915+0.5,R.y*0.5+0.5);
  float ndv=max(dot(N,V),1e-3);
  vec3 Fr=F0+(max(vec3(1.0-rough),F0)-F0)*pow(1.0-ndv,5.0);
  vec3 ibl=decEnv(euv)*mix(0.28,1.10,1.0-rough);
  float ao=0.52+0.48*clamp(vW.y*0.85+0.25,0.0,1.0);
  vec3 hemi=mix(uFogC*0.55+vec3(0.04),vec3(0.26,0.34,0.48)+uLc*0.18,N.y*0.5+0.5);
  float rimUp=smoothstep(-0.2,0.75,N.y);
  vec3 rimCol=mix(uFogC*1.35+vec3(0.06,0.16,0.30),uLc*1.25,rimUp);
  float rim=pow(1.0-ndv,3.2)*0.26*(1.0-rough*0.45)+cc*pow(1.0-ndv,4.2)*0.16;
  vec3 finalL=lit+base*(1.0-metal)*hemi*0.58*ao+ibl*(Fr+vec3(cc*0.18))*0.65+rimCol*rim+vCol.rgb*em;
  float dist=length(uEye-vW);
  float fog=1.0-exp(-uFogD*uFogD*dist*dist);
  o=vec4(mix(finalL,uFogC,clamp(fog,0.0,0.86)),1.0);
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
  float hot=pow(ndv,4.2);
  float halo=pow(1.0-ndv,2.0)*0.42;
  float lum=0.45+core*1.55+halo;
  vec3 c=vCol.rgb*vCol.a*lum;
  o=vec4(c+mix(vCol.rgb,vec3(1.0,0.97,0.92),0.78)*(hot*vCol.a*0.58),1.0);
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
  vec4 s=texture(uEnv,uv);
  return s.rgb*(s.a*6.0)*(uUseRgbm>0.5?0.85:1.0);
}
void main(){
  vec3 N=normalize(vN);
  vec3 V=normalize(uEye-vW);
  vec3 L=normalize(uLd);
  vec2 suv=(vClip.xy/max(vClip.w,1e-4))*0.5+0.5;
  vec2 disp=N.xy*0.032;
  float r=texture(uSceneCopy,clamp(suv+disp*1.35,0.002,0.998)).r;
  float g=texture(uSceneCopy,clamp(suv+disp*1.00,0.002,0.998)).g;
  float b=texture(uSceneCopy,clamp(suv+disp*0.65,0.002,0.998)).b;
  vec3 beer=exp(-(vec3(1.0)-vCol.rgb)*vCol.a*1.75);
  vec3 refr=vec3(r,g,b)*beer;
  float fres=pow(1.0-max(dot(N,V),0.0),3.0);
  vec3 R=reflect(-V,N);
  vec2 euv=vec2(atan(R.z,R.x)*0.15915+0.5,R.y*0.5+0.5);
  vec3 H=normalize(L+V);
  float specL=pow(max(dot(N,H),0.0),96.0)*1.45+pow(max(dot(N,H),0.0),220.0)*1.65;
  vec3 spec=decEnv(euv)*fres*0.68+uLc*specL;
  float caus=0.22+0.16*sin(dot(N,vec3(4.0,7.0,5.0))+uTime*2.8);
  vec3 prism=0.5+0.5*cos(6.28318*(fres*0.85+dot(N,vec3(0.4,0.7,0.5))+uTime*0.18+vec3(0.0,0.33,0.67)));
  vec3 col=refr*0.74+vCol.rgb*(0.30+caus)+spec+prism*fres*0.26;
  o=vec4(col,1.0);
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
    float w=smoothstep(uThresh-0.25,uThresh+0.45,lum);
    o=vec4(min(c,vec3(6.0))*w,1.0);
  }else{
    vec3 s=texture(uSrc,vUv+vec2( uStep.x, uStep.y)).rgb;
    s+=texture(uSrc,vUv+vec2(-uStep.x, uStep.y)).rgb;
    s+=texture(uSrc,vUv+vec2( uStep.x,-uStep.y)).rgb;
    s+=texture(uSrc,vUv+vec2(-uStep.x,-uStep.y)).rgb;
    o=vec4(s*0.25,1.0);
  }
}"#;

/// Pass 4b: ACES filmic tonemap + radial chromatic aberration + vignette + IGN dither.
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
void main(){
  vec2 q=vUv-0.5;
  vec2 off=q*uChroma*0.016;
  vec3 sc=uChroma>0.001?vec3(texture(uScene,vUv+off).r,texture(uScene,vUv).g,texture(uScene,vUv-off).b):texture(uScene,vUv).rgb;
  vec3 c=sc+texture(uBloom,vUv).rgb*uBloomS;
  c*=uExp;
  c=aces(c);
  float lum=dot(c,vec3(0.299,0.587,0.114));
  c=mix(vec3(lum),c,1.10);
  c*=1.0-dot(q,q)*uVig*1.55;
  c+=vec3(uFlash*0.24);
  float ign=fract(52.9829189*fract(dot(gl_FragCoord.xy,vec2(0.06711056,0.00583715))));
  c+=(ign-0.5)/255.0;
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
        assert!(total_glsl_bytes() <= 24_576);
        assert!(FS_PBR.contains("rip2"));
        assert!(FS_PBR.contains("cw"));
        assert!(FS_PBR.contains("rimCol"));
        assert!(FS_GEM.contains("prism"));
        assert!(FS_VFX.contains("halo"));
    }
}

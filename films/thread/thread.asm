; thread.asm - film II. A length of figured silk, close enough to count the filaments, and far enough to see what it is.
;
; One unit is one thread: warp i runs up the cloth at x = i + 0.5, weft j lies across it at y = j, and j is also time, in
; sixteenths. film_init reads the loom card (which warps rise on which pick, and which notes become birds) into a map
; with one byte per crossing. Everything else is geometry on that map: `hf` is the height of the cloth anywhere, `surf`
; says which thread is on top and how it lies, `shade` lights one yarn. Above the fell the same card holds the warps
; up or down in the open shed. Far away the crossings are averaged (a pyramid of dye coverages) and lit as two families of
; fibres at right angles, which is why the picture in the cloth can be there and not be seen.
        %include "lib/rt.inc"
        %include "thread/build/lanes.inc"
%define STR 2048                        ; crossings per row of the map
%define ROWS (NPICK+16)
%assign cocs_ (H*10000/1080)
%define COCS (%[cocs_].0*0.0001)                 ; 8 spare picks below and above
%define XO 1024                         ; x = 0 is column 1024, so a warp's voice is its column & 15
%define AMP 0.25                        ; how far a thread rides over or under
%define THK 0.34                        ; half its thickness

        section .bss
        alignb 64
cmap:    resb STR*ROWS+64
        alignb 64
fmap:   resw STR*ROWS+32                 ; arch of the float at each crossing's two edges, u8 pairs, 128 = level
        alignb 64
mips:   resq 1024*ROWS                  ; levels 1.. of 8 coverages (u8): kit red saffron bone sky | gold bone red
mipo:   resd 8                          ; first element of each level
liftb:   resq 1                          ; -> u32 lift mask per pick
weftc:  resq 1                          ; -> f32 r[NPICK] g[] b[]
        alignb 64
vibT:   resd 16
actT:   resd 16
cocs:   resd 1
pxs:    resd 1                          ; world units per pixel at distance 1
        alignb 64
cocb:   resd PIX
        section .rodata
        align 64
; dyes of the sixteen warps of one repeat: treadle, bass, five plucked, four mallets, three high, tick, batten
dyeR:   dd 0.06,0.72,0.80,0.80,0.80,0.80,0.80,0.62,0.62,0.62,0.62,0.05,0.05,0.05,0.035,0.42
dyeG:   dd 0.11,0.045,0.37,0.37,0.37,0.37,0.37,0.54,0.54,0.54,0.54,0.24,0.24,0.24,0.06,0.40
dyeB:   dd 0.34,0.018,0.03,0.03,0.03,0.03,0.03,0.40,0.40,0.40,0.40,0.27,0.27,0.27,0.20,0.42
; brocade dyes by code (0 none, 1 gold, 2 bone, 3 red)
broR:   dd 0,0.95,0.80,0.62,0,0,0,0,0,0,0,0,0,0,0,0
broG:   dd 0,0.60,0.74,0.032,0,0,0,0,0,0,0,0,0,0,0,0
broB:   dd 0,0.17,0.62,0.020,0,0,0,0,0,0,0,0,0,0,0,0
; dye coverage channel of each voice
grp:    db 0,1,2,2,2,2,2,3,3,3,3,4,4,4,0,3
        align 64
jitx:   dd 0.125,0.625,0.375,0.875,0.25,0.75,0.5,0.
jity:   dd 0.375,0.875,0.125,0.625,0.75,0.25,0.,0.5
f63:    times 16 dd 0.00396825396       ; 1/252
six:    dd 6
onei:   dd 1
i15:    dd 15

        section .text
; ---- frame variables: 64 bytes each at [r15+name]
%assign FO 0
%macro VAR 1-*
%rep %0
        %xdefine %1 FO
        %assign FO FO+64
%rotate 1
%endrep
%endmacro
        VAR ox,oy,oz,dx,dy,dz, vT,vph,vyf,vpk, tb,pX,pY,pZ, sU,sR,sM,sS,sID,dR,dG,dB,vSh, cR,cG,cB, aR,aG,aB,aC
        VAR rnd,rnd2,px,fp,wf, Lac,Lal,Lz_,Vac,Val,Vz_,Nac,Nal,Nz_, t0_,t1_,t2_,t3_, bcur,bnxt,uV,gm, spI, nR,nG,nB, tw,Hx,Hy,Hz, grain_, tcl, ivl
        VAR scal, scal2, Wx, Wy
%define slim scal2+16                    ; samples this block of pixels gets
%define smov scal2+20                    ; anything of the open shed in it?
%define kax scal                        ; u16: thread runs up the cloth
%define kgo scal+2                      ; u16: gilt thread
%define khit scal+4
%define kup scal+6
%define orsp scal+8
%define scnt scal+16
%define ssy scal+24
%define Z(n) [r15+n]
%define LN(n) [r14+(L_%+n)*4]{1to16}

; height of the cloth. zmm0 = x, zmm1 = y -> zmm0..; keeps zmm16-31, k1.
; HFB leaves: 0 fx, 1 fy, 2 ic, 3 jc (floats), 5 warp z, 6 weft z, 7 brocade z, 8 l0, 9 lx, 10 ly, 11 b0, 12 bx, 13 rx, 14 ry, 15 code
%define HU 31
%define HV 31
%macro HFB 0
        vaddk   zmm0, zmm0, 1024.0
        vaddk   zmm1, zmm1, 8.5
        vfloor  zmm2, zmm0
        vfloor  zmm3, zmm1
        vsubps  zmm0, zmm0, zmm2
        vsubps  zmm1, zmm1, zmm3
        vsubk   zmm0, zmm0, 0.5
        vsubk   zmm1, zmm1, 0.5
        vmaxk   zmm2, zmm2, 1.0
        vmink   zmm2, zmm2, 2046.0
        vmaxk   zmm3, zmm3, 1.0
        vmink   zmm3, zmm3, %[ROWSM2]
        vcvttps2dq zmm4, zmm2
        vcvttps2dq zmm5, zmm3
        vpslld  zmm5, zmm5, 11
        vpaddd  zmm4, zmm4, zmm5
        vpmovd2m k2, zmm1
        vpmovd2m k3, zmm0
        vpaddk  zmm5, zmm4, 2048
        opk3    vpsubd, zmm5{k2}, zmm4, 2048
        kxnorw  k4, k4, k4
        vpgatherdd zmm6{k4}, [rsi+zmm4-1]
        kxnorw  k4, k4, k4
        vpgatherdd zmm7{k4}, [rsi+zmm5-1]
        vpsrld  zmm15, zmm6, 8                  ; code here
        vpsrld  zmm12, zmm6, 16
        vmovdqa32 zmm12{k3}, zmm6               ; code of the next crossing across
        vpsrld  zmm10, zmm7, 8                  ; and of the next pick
        vmovaps zmm4, [ones]
        vptestmd k2, zmm15, [onei]{1to16}
        vmovaps zmm8{k2}{z}, zmm4
        vptestmd k2, zmm12, [onei]{1to16}
        vmovaps zmm9{k2}{z}, zmm4
        vptestmd k2, zmm10, [onei]{1to16}
        vmovaps zmm10{k2}{z}, zmm4
        vptestmd k2, zmm15, [six]{1to16}
        vmovaps zmm11{k2}{z}, zmm4
        vptestmd k2, zmm12, [six]{1to16}
        vmovaps zmm12{k2}{z}, zmm4
        vmulk   zmm5, zmm2, 0.6180340           ; yarns wander a little from their lines
        vma231k zmm5, zmm3, 0.093
        vma231k zmm5, zmm1, 0.093
        vfract  zmm5, zmm5, zmm6
        vfnmadd213ps zmm5, zmm5, zmm5           ; p(1-p)
        vmulk   zmm5, zmm5, 0.44
        vsubk   zmm5, zmm5, 0.055
        vmulk   zmm6, zmm3, 0.7548777
        vma231k zmm6, zmm2, 0.071
        vma231k zmm6, zmm0, 0.071
        vfract  zmm6, zmm6, zmm7
        vfnmadd213ps zmm6, zmm6, zmm6
        vmulk   zmm6, zmm6, 0.44
        vsubk   zmm6, zmm6, 0.055
        vaddps  zmm13, zmm0, zmm5
        vmulk   zmm13, zmm13, 1.92
        vmovaps zmm%[HU], zmm13
        vfnmadd213ps zmm13, zmm13, zmm4
        vmaxk   zmm13, zmm13, 0.0
        vsqrtps zmm13, zmm13                    ; rx
        vaddps  zmm14, zmm1, zmm6
        vmulk   zmm14, zmm14, 1.84
        vmovaps zmm%[HV], zmm14
        vfnmadd213ps zmm14, zmm14, zmm4
        vmaxk   zmm14, zmm14, 0.0
        vsqrtps zmm14, zmm14                    ; ry
        vmulps  zmm4, zmm1, zmm1
        vaddps  zmm4, zmm4, zmm4                ; Sy
        vsubps  zmm5, zmm10, zmm8
        vfmadd213ps zmm5, zmm4, zmm8            ; 0..1 up
        vmulk   zmm5, zmm5, 0.5                 ; 2*AMP
        vma231k zmm5, zmm13, THK
        vsubk   zmm5, zmm5, 0.59                ; warp z = (2h-1)A + b(rx-1)
        vmulps  zmm4, zmm0, zmm0
        vaddps  zmm4, zmm4, zmm4                ; Sx
        vsubps  zmm6, zmm9, zmm8
        vfmadd213ps zmm6, zmm4, zmm8
        vmulk   zmm6, zmm6, -0.5
        vma231k zmm6, zmm14, THK
        vsubk   zmm6, zmm6, 0.09                ; weft z = -(2h-1)A + b(ry-1)
        vsubps  zmm7, zmm12, zmm11
        vfmadd213ps zmm7, zmm4, zmm11
        vmulk   zmm4, zmm7, 0.36
        vaddk   zmm4, zmm4, 0.70                ; its half width
        vdivps  zmm4, zmm%[HV], zmm4
        vfnmadd213ps zmm4, zmm4, [ones]
        vmaxk   zmm4, zmm4, 0.0
        vsqrtps zmm4, zmm4
        vmulk   zmm7, zmm7, 1.20
        vma231k zmm7, zmm4, 0.27
        vsubk   zmm7, zmm7, 1.02
%endmacro
%assign ROWSM2i ROWS-2
%define ROWSM2 %[ROWSM2i].0
        [section .rodata]
        align 64
ones:   times 16 dd 1.0
        __?SECT?__
%define HU 30
%define HV 30
hf:     vmovaps zmm31, zmm1
        HFB
        vmaxps  zmm0, zmm5, zmm6
        vmaxps  zmm0, zmm0, zmm7
        vcmpps  k2, zmm31, Z(vyf), 14           ; beyond the fell there is no cloth
        vcmpk   k3, zmm2, lt, 64.0              ; nor past the selvedges
        korw    k2, k2, k3
        vcmpk   k3, zmm2, gt, 1983.0
        korw    k2, k2, k3
        vmovk   zmm1, -9.0
        vmovaps zmm0{k2}, zmm1
        ret

; ---- value noise on a line, one lane per yarn: q = zmm0, id = zmm8 (int) -> zmm0 in -1..1. clobbers 0-7, 9, 10
fil:    vfloor  zmm9, zmm0
        vsubps  zmm10, zmm0, zmm9
        vcvtps2dq zmm9, zmm9
        vpmulk  zmm7, zmm8, 0x2545f491
        vpaddd  zmm9, zmm9, zmm7
        vmovdqa32 zmm0, zmm9
        call    vhashf
        vmovaps zmm7, zmm0
        vpaddk  zmm0, zmm9, 1
        call    vhashf
        vsmooth zmm10, zmm1
        vmix    zmm7, zmm0, zmm10
        vaddps  zmm0, zmm7, zmm7
        vsubk   zmm0, zmm0, 1.0
        ret
; the cone lobe of a fibre: zmm0 = T.L, zmm1 = T.V -> zmm0 = cos of the angle off the mirror cone, 0..1. clobbers 2,3
%macro LOBE 0
        vmovaps zmm2, [ones]
        vfnmadd231ps zmm2, zmm0, zmm0
        vmovaps zmm3, [ones]
        vfnmadd231ps zmm3, zmm1, zmm1
        vmulps  zmm2, zmm2, zmm3
        vmaxk   zmm2, zmm2, 0.0
        vsqrtps zmm2, zmm2
        vfnmadd231ps zmm2, zmm0, zmm1
        vmaxk   zmm0, zmm2, 0.0
        vmink   zmm0, zmm0, 1.0
%endmacro
; ---- light one yarn. in: sU across -1..1, sR, sM slope, sS along, sID, dye, vSh, kax, kgo, view d. out cR cG cB
shade:  kmovw   k1, Z(kax)
        ; swizzle light and view into (across, along, up)
        vbroadcastss zmm16, [r14+L_lx*4]
        vbroadcastss zmm17, [r14+L_ly*4]
        vblendmps zmm18{k1}, zmm17, zmm16       ; L across
        vblendmps zmm19{k1}, zmm16, zmm17       ; L along
        vbroadcastss zmm20, [r14+L_lz*4]
        vxorps  zmm0, zmm0, zmm0
        vsubps  zmm0, zmm0, Z(dx)
        vxorps  zmm1, zmm1, zmm1
        vsubps  zmm1, zmm1, Z(dy)
        vxorps  zmm2, zmm2, zmm2
        vsubps  zmm2, zmm2, Z(dz)
        call    vnorm3
        vblendmps zmm21{k1}, zmm1, zmm0         ; V across
        vblendmps zmm22{k1}, zmm0, zmm1         ; V along
        vmovaps zmm23, zmm2
        ; filaments: they wind round the yarn
        vmovaps zmm24, Z(sU)
        vmulps  zmm0, zmm24, zmm24
        vmulk   zmm0, zmm0, 0.25
        vaddk   zmm0, zmm0, 1.0
        vmulps  zmm25, zmm0, zmm24              ; about asin u
        vmulk   zmm0, zmm25, 8.5
        vmovaps zmm26, Z(sS)
        vmovaps zmm27, Z(tw)
        vmulps  zmm1, zmm26, zmm27
        vmulk   zmm1, zmm1, 10.0
        vsubps  zmm0, zmm0, zmm1
        vmovaps zmm28, zmm0
        vmovdqa32 zmm8, Z(sID)
        call    fil
        vmovaps zmm29, zmm0
        vmulk   zmm0, zmm28, 2.7
        vma231k zmm0, zmm26, 0.31
        call    fil
        vma231k zmm29, zmm0, 0.8                ; filament relief
        vmovk   zmm1, 1.15                      ; gone before it can alias
        vmovaps zmm2, Z(fp)
        vma231k zmm1, zmm2, -7.0
        vsat    zmm1
        vmulps  zmm29, zmm29, zmm1
        ; slubs: slow brightness along the yarn
        vmulk   zmm0, zmm26, 0.37
        call    fil
        vmovaps zmm30, zmm0
        vmovaps zmm3, Z(sM)                     ; and it never lies quite level
        vma231k zmm3, zmm0, 0.085
        vmovaps Z(sM), zmm3
        ; normal
        vmovaps zmm5, Z(sR)
        vmovaps zmm0, zmm24
        vma231k zmm0, zmm29, 0.42
        vmovaps zmm3, Z(sM)
        vmulps  zmm1, zmm3, zmm5
        vxorps  zmm4, zmm4, zmm4
        vsubps  zmm1, zmm4, zmm1
        vmaxk   zmm2, zmm5, 0.06
        ; gilt: a flat strip wound on the core, each turn its own small mirror
        kmovw   k2, Z(kgo)
        kortestw k2, k2
        jz      .ng
        vmulk   zmm6, zmm26, 2.3
        vma231k zmm6, zmm24, 0.42
        vfloor  zmm7, zmm6
        vsubps  zmm6, zmm6, zmm7
        vsubk   zmm6, zmm6, 0.5
        vmovaps zmm12, zmm0
        vmovaps zmm13, zmm1
        vmovaps zmm14, zmm2
        vcvtps2dq zmm0, zmm7
        vpaddd  zmm0, zmm0, Z(sID)
        vmovaps zmm15, zmm6
        call    vhashf
        vsubk   zmm0, zmm0, 0.5
        vmulk   zmm0, zmm0, 0.35
        vma231k zmm0, zmm15, 1.5
        vmovk   zmm1, 1.1
        vma231k zmm1, zmm1, 0.0
        vmovaps zmm2, Z(fp)
        vmulk   zmm2, zmm2, -3.6
        vaddps  zmm1, zmm1, zmm2
        vsat    zmm1
        vmulps  zmm0, zmm0, zmm1
        vaddps  zmm13{k2}, zmm13, zmm0
        vmovaps zmm0, zmm12
        vmovaps zmm1, zmm13
        vmovaps zmm2, zmm14
.ng:    call    vnorm3
        vmovaps zmm9, zmm0                      ; N
        vmovaps zmm10, zmm1
        vmovaps zmm11, zmm2
        vmulps  zmm12, zmm9, zmm18
        vfmadd231ps zmm12, zmm10, zmm19
        vfmadd231ps zmm12, zmm11, zmm20         ; N.L
        vmulps  zmm13, zmm9, zmm21
        vfmadd231ps zmm13, zmm10, zmm22
        vfmadd231ps zmm13, zmm11, zmm23         ; N.V
        ; fibre direction: along the yarn, turned by the twist round the surface
        vmovaps zmm0, zmm27
        vma231k zmm0, zmm29, 0.11
        vmovaps zmm5, Z(sR)
        vmovaps zmm3, Z(sM)
        vmulps  zmm1, zmm0, zmm5                ; across part
        vmulps  zmm2, zmm0, zmm24
        vsubps  zmm2, zmm3, zmm2                ; up part: slope - twist*u
        vmovaps zmm6, [ones]
        vfmadd231ps zmm6, zmm1, zmm1
        vfmadd231ps zmm6, zmm2, zmm2
        vrsqrt14ps zmm6, zmm6
        vmulps  zmm0, zmm1, zmm18
        vaddps  zmm0, zmm0, zmm19
        vfmadd231ps zmm0, zmm2, zmm20
        vmulps  zmm0, zmm0, zmm6                ; T.L
        vmulps  zmm4, zmm1, zmm21
        vaddps  zmm4, zmm4, zmm22
        vfmadd231ps zmm4, zmm2, zmm23
        vmulps  zmm1, zmm4, zmm6                ; T.V
        LOBE
        vmulps  zmm0, zmm0, zmm0
        vmulps  zmm0, zmm0, zmm0
        vmulps  zmm14, zmm0, zmm0               ; ^8  coloured sheen
        vmulps  zmm15, zmm14, zmm14
        vmulps  zmm14, zmm15, zmm14             ; 24
        vmulps  zmm15, zmm15, zmm14             ; 40
        vmulps  zmm15, zmm15, zmm15             ; 80 the white line
        vma231k zmm14, zmm0, 0.10               ; and a broad glow under it
        ; masks
        vmovaps zmm8, Z(vSh)
        vmulk   zmm0, zmm12, 0.86
        vaddk   zmm0, zmm0, 0.10
        vsat    zmm0
        vmulps  zmm0, zmm0, zmm8                ; diffuse
        vmulk   zmm1, zmm12, 1.35
        vaddk   zmm1, zmm1, 0.04
        vmaxk   zmm1, zmm1, 0.0
        vmulps  zmm1, zmm1, zmm8
        vmulk   zmm2, zmm13, 2.5
        vsat    zmm2
        vmulps  zmm1, zmm1, zmm2                ; light and eye both see it
        vmulk   zmm30, zmm30, 0.16
        vaddk   zmm30, zmm30, 1.0
        vma231k zmm30, zmm29, 0.30
        vmulps  zmm0, zmm0, zmm30
        vmulps  zmm14, zmm14, zmm1
        vmulps  zmm15, zmm15, zmm1
        vmulps  zmm14, zmm14, zmm30
        ; gilt: mirror lobes about the half vector instead
        kmovw   k2, Z(kgo)
        kortestw k2, k2
        jz      .ng2
        vmovaps zmm28, zmm0
        vmovaps zmm26, zmm1
        vaddps  zmm0, zmm18, zmm21
        vaddps  zmm1, zmm19, zmm22
        vaddps  zmm2, zmm20, zmm23
        call    vnorm3
        vmulps  zmm0, zmm0, zmm9
        vfmadd231ps zmm0, zmm1, zmm10
        vfmadd231ps zmm0, zmm2, zmm11
        vmaxk   zmm0, zmm0, 0.0
        vmulps  zmm0, zmm0, zmm0
        vmulps  zmm0, zmm0, zmm0
        vmulps  zmm1, zmm0, zmm0                ; ^8
        vmulps  zmm2, zmm1, zmm1
        vmulps  zmm2, zmm2, zmm2
        vmulps  zmm2, zmm2, zmm1                ; ^40
        vmulk   zmm1, zmm1, 0.9
        vma231k zmm1, zmm2, 5.0
        vmulps  zmm14{k2}, zmm1, zmm26
        vmulk   zmm15{k2}, zmm15, 0.15
        vmovaps zmm0, zmm28
        vmulk   zmm0{k2}, zmm0, 0.45
.ng2:   vmulk   zmm0, zmm0, 0.16
        vma231k zmm0, zmm14, 1.50               ; times dye
        vmulk   zmm1, zmm15, 0.15               ; plain
        vma231k zmm0, zmm15, 5.0
        ; down at the edges: loose ends of filament hold the light that comes from behind
        vmovaps zmm2, [ones]
        vsubps  zmm2, zmm2, zmm13
        vsat    zmm2
        vmulps  zmm3, zmm2, zmm2
        vmulps  zmm3, zmm3, zmm2
        vmulps  zmm3, zmm3, zmm8
        vma231k zmm0, zmm3, 0.30
        vma231k zmm1, zmm3, 0.012
        ; the fill: a little cool light from behind the camera's other shoulder, and what the cloth passes round
        vmulk   zmm2, zmm11, 0.6
        vsubps  zmm2, zmm2, zmm9
        vaddk   zmm2, zmm2, 0.5
        vmaxk   zmm2, zmm2, 0.0
        vmulps  zmm2, zmm2, LN(key2)
        vmulk   zmm2, zmm2, 0.10
        ; pool of light
        vmovaps zmm3, Z(pX)
        vsubps  zmm3, zmm3, LN(tx)
        vmovaps zmm4, Z(pY)
        vsubps  zmm4, zmm4, LN(ty)
        vmulps  zmm3, zmm3, zmm3
        vfmadd231ps zmm3, zmm4, zmm4
        vbroadcastss zmm4, [r14+L_lr*4]
        vmulps  zmm4, zmm4, zmm4
        vdivps  zmm3, zmm3, zmm4
        vaddk   zmm3, zmm3, 1.0
        vmulps  zmm3, zmm3, zmm3                ; (1 + r2/R2)^2: a lamp, not a disc
        vbroadcastss zmm4, [r14+L_li*4]
        vdivps  zmm3, zmm4, zmm3
        vmovaps Z(spI), zmm3
        vmulps  zmm4, zmm2, zmm3
        vfmadd231ps zmm4, zmm0, zmm3            ; dye factor
        vmulps  zmm1, zmm1, zmm3                ; white factor
        vmulk   zmm5, zmm4, 1.06                ; the lamp is warm
        vmulps  zmm5, zmm5, Z(dR)
        vma231k zmm5, zmm1, 1.10
        vmovaps Z(cR), zmm5
        vmulps  zmm5, zmm4, Z(dG)
        vfmadd231ps zmm5, zmm1, [ones]
        vmovaps Z(cG), zmm5
        vmulk   zmm5, zmm4, 0.90
        vma231k zmm5, zmm2, 0.02
        vmulps  zmm5, zmm5, Z(dB)
        vma231k zmm5, zmm1, 0.84
        vmovaps Z(cB), zmm5
        ret

; ---- stray filaments standing just off the cloth: one curved hair in some cells of a coarse grid. adds to cR cG cB
hairs:  vmovk   zmm0, 0.46
        vsubps  zmm0, zmm0, Z(oz)
        vdivps  zmm0, zmm0, Z(dz)
        vmovaps zmm20, Z(ox)
        vfmadd231ps zmm20, zmm0, Z(dx)
        vmovaps zmm21, Z(oy)
        vfmadd231ps zmm21, zmm0, Z(dy)
        vmulps  zmm22, zmm0, [pxs]{1to16}
        vmulk   zmm22, zmm22, 0.8
        vmaxk   zmm22, zmm22, 0.022             ; half width, never under a pixel
        vpxord  zmm23, zmm23, zmm23
%assign hi 0
%rep 2
        %if hi==0
        vmulk   zmm0, zmm20, 0.151
        vmulk   zmm1, zmm21, 0.151
        %else
        vmulk   zmm0, zmm20, 0.083
        vma231k zmm0, zmm21, 0.047
        vmulk   zmm1, zmm21, 0.083
        vma231k zmm1, zmm20, -0.047
        %endif
        vfloor  zmm2, zmm0
        vfloor  zmm3, zmm1
        vsubps  zmm24, zmm0, zmm2
        vsubps  zmm25, zmm1, zmm3
        vsubk   zmm24, zmm24, 0.5
        vsubk   zmm25, zmm25, 0.5
        vcvtps2dq zmm2, zmm2
        vcvtps2dq zmm3, zmm3
        vpmulk  zmm2, zmm2, 0x27d4eb2f
        vpmulk  zmm3, zmm3, 0x165667b1
        vpaddd  zmm0, zmm2, zmm3
        vpaddk  zmm0, zmm0, hi*77
        call    vhash
        vmovdqa32 zmm26, zmm0
        call    vu2f
        vmulk   zmm0, zmm0, 6.2831853
        call    vsincos
        vmulps  zmm2, zmm24, zmm1
        vfmadd231ps zmm2, zmm25, zmm0           ; along
        vmulps  zmm3, zmm25, zmm1
        vfnmadd231ps zmm3, zmm24, zmm0          ; across
        vpandk  zmm4, zmm26, 255
        vcvtdq2ps zmm4, zmm4
        vmulk   zmm4, zmm4, 0.0082
        vsubk   zmm4, zmm4, 1.05                ; bend
        vmulps  zmm5, zmm2, zmm2
        vmulps  zmm6, zmm5, zmm2
        vfmadd231ps zmm3, zmm5, zmm4
        vma231k zmm3, zmm6, 1.3
        vabs    zmm3, zmm3
        %if hi==0
        vmulk   zmm3, zmm3, 6.62
        %else
        vmulk   zmm3, zmm3, 10.48
        %endif
        vdivps  zmm3, zmm3, zmm22
        vmovaps zmm6, [ones]
        vsubps  zmm3, zmm6, zmm3
        vmaxk   zmm3, zmm3, 0.0
        vfnmadd231ps zmm6, zmm5, [f4]{1to16}
        vmaxk   zmm6, zmm6, 0.0                 ; tapers out inside its cell
        vmulps  zmm3, zmm3, zmm6
        vptestmd k2, zmm26, [hmask]{1to16}      ; most cells have none
        vpxord  zmm3{k2}, zmm3, zmm3
        vaddps  zmm23, zmm23, zmm3
%assign hi hi+1
%endrep
        vmovk   zmm0, 0.022
        vdivps  zmm0, zmm0, zmm22
        vmulps  zmm23, zmm23, zmm0
        vmulps  zmm23, zmm23, Z(spI)
        vcmpps  k2, zmm21, Z(vyf), 1
        kmovw   k1, Z(khit)
        kandw   k1, k1, k2
        vmovaps zmm0, Z(cR)
        vma231k zmm0{k1}, zmm23, 0.50
        vmovaps Z(cR), zmm0
        vmovaps zmm0, Z(cG)
        vma231k zmm0{k1}, zmm23, 0.43
        vmovaps Z(cG), zmm0
        vmovaps zmm0, Z(cB)
        vma231k zmm0{k1}, zmm23, 0.34
        vmovaps Z(cB), zmm0
        ret
        [section .rodata]
f4:     dd 7.0
hmask:  dd 0x30000
        __?SECT?__

; ---- which thread is on top at pX, pY, and how it lies
%define HU 30
%define HV 31
surf:   vmovaps zmm0, Z(pX)
        vmovaps zmm1, Z(pY)
        HFB
        vmaxps  zmm4, zmm5, zmm6
        vcmpps  k3, zmm7, zmm4, 13              ; brocade
        vcmpps  k1, zmm5, zmm6, 14
        kandnw  k1, k3, k1                      ; warp
        kmovw   Z(kax), k1
        vmaxps  zmm4, zmm4, zmm7
        vmovaps Z(pZ), zmm4
        ; across, along
        vmovaps zmm4, zmm31
        vmovaps zmm4{k1}, zmm30
        vmaxk   zmm4, zmm4, -0.999
        vmink   zmm4, zmm4, 0.999
        vmovaps Z(sU), zmm4
        vmovaps zmm14{k1}, zmm13
        vmovaps Z(sR), zmm14
        vmovaps zmm4, Z(pX)
        vmovaps zmm4{k1}, Z(pY)
        vmovaps Z(sS), zmm4
        ; slope
        vsubps  zmm4, zmm9, zmm8
        vmulps  zmm4, zmm4, zmm0
        vmulk   zmm4, zmm4, -2.0
        vsubps  zmm5, zmm10, zmm8
        vmulps  zmm5, zmm5, zmm1
        vaddps  zmm4{k1}, zmm5, zmm5
        vsubps  zmm5, zmm12, zmm11
        vmulps  zmm5, zmm5, zmm0
        vmulk   zmm4{k3}, zmm5, 5.0
        vmovaps Z(sM), zmm4
        ; names
        vcvttps2dq zmm5, zmm2
        vcvttps2dq zmm6, zmm3
        ; a float is bowed: it leaves one tie and comes down to the next, so it takes the light in its middle
        vpslld  zmm7, zmm6, 11
        vpaddd  zmm7, zmm7, zmm5
        lea     rax, [fmap]
        kxnorw  k4, k4, k4
        vpgatherdd zmm9{k4}, [rax+zmm7*2]
        vpandk  zmm10, zmm9, 255
        vpsrld  zmm9, zmm9, 8
        vpandk  zmm9, zmm9, 255
        vcvtdq2ps zmm10, zmm10
        vcvtdq2ps zmm9, zmm9
        vmovaps zmm12, zmm0
        vmovaps zmm12{k1}, zmm1
        vaddk   zmm12, zmm12, 0.5
        vsubps  zmm9, zmm9, zmm10
        vfmadd231ps zmm10, zmm9, zmm12
        vsubk   zmm10, zmm10, 128.0
        vmovk   zmm9, -0.0040
        vmovk   zmm11, -0.0052
        vmovaps zmm9{k3}, zmm11
        vfmadd231ps zmm4, zmm10, zmm9
        vmovaps Z(sM), zmm4
        vpaddk  zmm7, zmm6, 5000
        vpaddk  zmm7{k3}, zmm6, 9000
        vmovdqa32 zmm7{k1}, zmm5
        vmovdqa32 Z(sID), zmm7
        ; dye
        vpandd  zmm5, zmm5, [i15]{1to16}
        vpsrld  zmm15, zmm15, 1
        vpandk  zmm15, zmm15, 3
        vpaddk  zmm6, zmm6, -8
        vpxord  zmm7, zmm7, zmm7
        vpmaxsd zmm6, zmm6, zmm7
        vpminsd zmm6, zmm6, [npm1]{1to16}
        mov     rax, [weftc]
%assign ci 0
%rep 3
        kxnorw  k4, k4, k4
        vgatherdps zmm0{k4}, [rax+zmm6*4+ci*4*NPICK]
        %if ci==0
        vpermps zmm0{k1}, zmm5, [dyeR]
        vpermps zmm0{k3}, zmm15, [broR]
        vmovaps Z(dR), zmm0
        %elif ci==1
        vpermps zmm0{k1}, zmm5, [dyeG]
        vpermps zmm0{k3}, zmm15, [broG]
        vmovaps Z(dG), zmm0
        %else
        vpermps zmm0{k1}, zmm5, [dyeB]
        vpermps zmm0{k3}, zmm15, [broB]
        vmovaps Z(dB), zmm0
        %endif
%assign ci ci+1
%endrep
        opk3    vpcmpeqd, k2{k3}, zmm15, 1
        kmovw   Z(kgo), k2
        vmovk   zmm0, -0.20
        vmovk   zmm1, 0.34
        vmovaps zmm0{k1}, zmm1
        vmovk   zmm1, 0.10
        vmovaps zmm0{k3}, zmm1
        vmovaps Z(tw), zmm0
        ; no two yarns took the dye alike
        vmovdqa32 zmm0, Z(sID)
        call    vhashf
        vmulk   zmm0, zmm0, 0.30
        vaddk   zmm0, zmm0, 0.85
        vmulps  zmm1, zmm0, Z(dR)
        vmovaps Z(dR), zmm1
        vmulps  zmm1, zmm0, Z(dG)
        vmovaps Z(dG), zmm1
        vmulps  zmm1, zmm0, Z(dB)
        vmovaps Z(dB), zmm1
        ret
        [section .rodata]
npm1:   dd NPICK-1
        __?SECT?__

; ---- the cloth from afar: coverages out of the pyramid at pX, pY, footprint fp -> nR nG nB
afar:   vmovaps zmm0, Z(fp)
        call    vlog2
        vmaxk   zmm0, zmm0, 1.0
        vmink   zmm0, zmm0, 5.98
        vfloor  zmm1, zmm0
        vsubps  zmm31, zmm0, zmm1               ; between levels
        vcvttps2dq zmm30, zmm1
        lea     rax, [mips]
%assign q 0
%rep 8
%assign q_16 q+16
        vpxord  zmm%[q_16], zmm%[q_16], zmm%[q_16]
%assign q q+1
%endrep
        mov     ecx, 2
.lev:   vpermd  zmm8, zmm30, [mipoz]            ; first element
        vmovdqa32 zmm1, [onesi]
        vpsllvd zmm1, zmm1, zmm30
        vcvtdq2ps zmm1, zmm1                    ; 2^level
        vmovdqa32 zmm9, [w2048]
        vpsrlvd zmm9, zmm9, zmm30               ; row length
        vmovaps zmm2, Z(pX)
        vaddk   zmm2, zmm2, 1024.0
        vdivps  zmm2, zmm2, zmm1
        vsubk   zmm2, zmm2, 0.5
        vmaxk   zmm2, zmm2, 0.0
        vmovaps zmm3, Z(pY)
        vaddk   zmm3, zmm3, 8.5
        vdivps  zmm3, zmm3, zmm1
        vsubk   zmm3, zmm3, 0.5
        vmaxk   zmm3, zmm3, 0.0
        vcvttps2dq zmm4, zmm2
        vcvttps2dq zmm5, zmm3
        vpsubd  zmm10, zmm9, [onesi]
        vpsubd  zmm10, zmm10, [onesi]
        vpminsd zmm4, zmm4, zmm10
        vmovdqa32 zmm10, [rowsz]
        vpsrlvd zmm10, zmm10, zmm30
        vpsubd  zmm10, zmm10, [onesi]
        vpsubd  zmm10, zmm10, [onesi]
        vpminsd zmm5, zmm5, zmm10
        vcvtdq2ps zmm6, zmm4
        vcvtdq2ps zmm7, zmm5
        vsubps  zmm2, zmm2, zmm6
        vsubps  zmm3, zmm3, zmm7
        vpmulld zmm5, zmm5, zmm9
        vpaddd  zmm4, zmm4, zmm5
        vpaddd  zmm4, zmm4, zmm8
        vmovaps zmm10, [ones]
        vsubps  zmm10, zmm10, zmm31
        cmp     ecx, 1
        jne     .w0
        vmovaps zmm10, zmm31
.w0:    vmulps  zmm10, zmm10, [f63]
        vmulps  zmm11, zmm10, zmm3              ; upper row
        vsubps  zmm12, zmm10, zmm11
%macro FTAP 2                           ; weight reg, index reg
        kxnorw  k4, k4, k4
        vpgatherdd zmm0{k4}, [rax+%2*8]
        kxnorw  k4, k4, k4
        vpgatherdd zmm1{k4}, [rax+%2*8+4]
%assign q 0
%rep 4
        vpsrld  zmm5, zmm0, q*8
        vpsrld  zmm6, zmm1, q*8
        vpandk  zmm5, zmm5, 255
        vpandk  zmm6, zmm6, 255
        vcvtdq2ps zmm5, zmm5
        vcvtdq2ps zmm6, zmm6
%assign q_16 q+16
        vfmadd231ps zmm%[q_16], zmm5, %1
%assign q_20 q+20
        vfmadd231ps zmm%[q_20], zmm6, %1
%assign q q+1
%endrep
%endmacro
        vmulps  zmm13, zmm12, zmm2
        vsubps  zmm12, zmm12, zmm13
        FTAP    zmm12, zmm4
        vpaddd  zmm4, zmm4, [onesi]
        FTAP    zmm13, zmm4
        vpaddd  zmm4, zmm4, zmm9
        vmulps  zmm13, zmm11, zmm2
        vsubps  zmm11, zmm11, zmm13
        FTAP    zmm13, zmm4
        vpsubd  zmm4, zmm4, [onesi]
        FTAP    zmm11, zmm4
        vpaddd  zmm30, zmm30, [onesi]
        dec     ecx
        jnz     .lev
        ; the cloth does not hang flat: slow swells, and every yarn a little off level, so the sheen moves over it in tongues
        vmovaps zmm0, Z(pX)
        vmulk   zmm0, zmm0, 0.0031
        vmovaps zmm1, Z(pY)
        vmulk   zmm1, zmm1, 0.0044
        vmovups Z(Hx), zmm0
        vmovups Z(Hz), zmm1
        call    n2
        vmovaps zmm31, zmm0
        vmovups zmm0, Z(Hx)
        vmovups zmm1, Z(Hz)
        vmulk   zmm0, zmm0, 1.9
        vmulk   zmm1, zmm1, 1.4
        vaddk   zmm0, zmm0, 7.3
        call    n2
        vmovaps zmm30, zmm0
        vmovaps zmm0, Z(pY)
        vmulk   zmm0, zmm0, 0.37
        vmovaps zmm1, Z(pX)
        vma231k zmm0, zmm1, 0.0013
        vmovdqa32 zmm8, [onesi]
        call    fil
        vmovaps zmm29, zmm0
        ; the two families of fibres, lit: warps run up, wefts across
        vxorps  zmm0, zmm0, zmm0
        vsubps  zmm0, zmm0, Z(dx)
        vxorps  zmm1, zmm1, zmm1
        vsubps  zmm1, zmm1, Z(dy)
        vxorps  zmm2, zmm2, zmm2
        vsubps  zmm2, zmm2, Z(dz)
        call    vnorm3
        vmovaps zmm8, zmm0
        vmovaps zmm9, zmm1
        vmovaps zmm15, zmm2
        vmulk   zmm30, zmm30, 0.19
        vmulk   zmm31, zmm31, 0.40
        vma231k zmm31, zmm29, 0.10
        vmovaps zmm0, Z(Wy)                     ; and it hangs (the lamp is broad: a slope turns the sheen less than a mirror)
        vma231k zmm30, zmm0, 0.5
        vmovaps zmm0, Z(Wx)
        vma231k zmm31, zmm0, 0.36
        vbroadcastss zmm0, [r14+L_ly*4]
        vbroadcastss zmm1, [r14+L_lz*4]
        vfmadd231ps zmm0, zmm1, zmm30
        vmovaps zmm1, zmm9
        vfmadd231ps zmm1, zmm15, zmm30
        LOBE
        vmulps  zmm0, zmm0, zmm0
        vmulps  zmm0, zmm0, zmm0
        vmulps  zmm10, zmm0, zmm0
        vmulps  zmm10, zmm10, zmm0              ; ^12, warp
        vbroadcastss zmm0, [r14+L_lx*4]
        vbroadcastss zmm1, [r14+L_lz*4]
        vfmadd231ps zmm0, zmm1, zmm31
        vmovaps zmm1, zmm8
        vfmadd231ps zmm1, zmm15, zmm31
        LOBE
        vmulps  zmm0, zmm0, zmm0
        vmulps  zmm0, zmm0, zmm0
        vmulps  zmm11, zmm0, zmm0
        vmulps  zmm11, zmm11, zmm0              ; ^12, weft
        vbroadcastss zmm12, [r14+L_lz*4]
        vmulk   zmm12, zmm12, 0.06
        vmovaps zmm13, zmm12
        vma231k zmm12, zmm10, 0.75              ; warp factor
        vmulps  zmm14, zmm11, zmm11
        vmovaps zmm15, zmm13
        vma231k zmm15, zmm11, 0.20              ; ground weft: bound down tight, it shows little
        vma231k zmm13, zmm11, 0.34              ; floss
        vma231k zmm13, zmm14, 1.25
        vmulk   zmm1, zmm29, 0.35
        vaddk   zmm1, zmm1, 0.9
        vmulps  zmm13, zmm13, zmm1
        vmulk   zmm14, zmm14, 2.4
        vma231k zmm14, zmm11, 0.5
        vma231k zmm14, zmm12, 0.10              ; gilt
        ; dyes
%macro DYE 7                            ; out, then five warp dye values, one name of the weft plane
        vmulk   zmm0, zmm16, %2
        vma231k zmm0, zmm17, %3
        vma231k zmm0, zmm18, %4
        vma231k zmm0, zmm19, %5
        vma231k zmm0, zmm20, %6
        vmovaps %1, zmm0
%endmacro
        DYE     zmm24, 0.05,0.72,0.80,0.60,0.05, 0
        DYE     zmm25, 0.09,0.045,0.37,0.52,0.24, 0
        DYE     zmm26, 0.28,0.018,0.03,0.40,0.27, 0
        vmovaps zmm27, [ones]
%assign q 16
%rep 8
        vsubps  zmm27, zmm27, zmm%[q]
%assign q q+1
%endrep
        vmaxk   zmm27, zmm27, 0.0               ; ground weft
        vmovaps zmm6, Z(pY)
        vcvtps2dq zmm6, zmm6
        vpxord  zmm7, zmm7, zmm7
        vpmaxsd zmm6, zmm6, zmm7
        vpminsd zmm6, zmm6, [npm1]{1to16}
        mov     rdx, [weftc]
%macro FCH 6                            ; out var, warp dye reg, plane, gold, bone, red
        kxnorw  k4, k4, k4
        vgatherdps zmm0{k4}, [rdx+zmm6*4+%3*4*NPICK]
        vmulps  zmm0, zmm0, zmm27
        vmulps  zmm0, zmm0, zmm15
        vmulk   zmm1, zmm22, %5
        vma231k zmm1, zmm23, %6
        vfmadd231ps zmm0, zmm1, zmm13
        vfmadd231ps zmm0, %2, zmm12
        vmulk   zmm1, zmm21, %4
        vfmadd231ps zmm0, zmm1, zmm14
        vmulps  zmm0, zmm0, zmm28
        vmovaps Z(%1), zmm0
%endmacro
        vmovaps zmm3, Z(pX)
        vsubps  zmm3, zmm3, LN(tx)
        vmovaps zmm4, Z(pY)
        vsubps  zmm4, zmm4, LN(ty)
        vmulps  zmm3, zmm3, zmm3
        vfmadd231ps zmm3, zmm4, zmm4
        vbroadcastss zmm4, [r14+L_lr*4]
        vmulps  zmm4, zmm4, zmm4
        vdivps  zmm3, zmm3, zmm4
        vaddk   zmm3, zmm3, 1.0
        vmulps  zmm3, zmm3, zmm3
        vbroadcastss zmm4, [r14+L_li*4]
        vdivps  zmm28, zmm4, zmm3
        FCH     nR, zmm24, 0, 0.95, 0.80, 0.60
        FCH     nG, zmm25, 1, 0.60, 0.74, 0.026
        FCH     nB, zmm26, 2, 0.17, 0.62, 0.008
        ret
        [section .rodata]
        align 64
onesi:  times 16 dd 1
w2048:  times 16 dd 2048
rowsz:  times 16 dd ROWS
        __?SECT?__
        [section .data]
        align 64
mipoz:  times 16 dd 0
        __?SECT?__

; ---- above the fell: the open shed. Finds the nearest warp, the pick being laid, or the reed. Updates tb and the yarn.
%define SHLEN 170.0
upper:  vmovaps zmm0, Z(vpk)
        vcvtps2dq zmm0, zmm0
        vpxord  zmm2, zmm2, zmm2
        vpaddd  zmm1, zmm0, [onesi]
        vpmaxsd zmm0, zmm0, zmm2
        vpminsd zmm1, zmm1, [npm1]{1to16}
        mov     rax, [liftb]
        kxnorw  k4, k4, k4
        vpgatherdd zmm16{k4}, [rax+zmm0*4]
        kxnorw  k4, k4, k4
        vpgatherdd zmm17{k4}, [rax+zmm1*4]
        vmovdqa32 zmm2, Z(vpk)
        vpmovd2m k4, zmm2                       ; before the first pick everything is down
        vpxord  zmm16{k4}, zmm16, zmm16
        vmovdqa32 Z(bcur), zmm16
        vmovdqa32 Z(bnxt), zmm17
        vmovaps zmm0, Z(vph)
        vmulk   zmm0, zmm0, 1.4
        vsat    zmm0
        vsmooth zmm0, zmm1
        vmovaps zmm30, zmm0                     ; how far the shed has changed
        vmovaps zmm31, Z(rnd2)                  ; -1..1 swing of a ringing string
        kxorw   k5, k5, k5                      ; anything up here nearer?
%assign gi 0
%rep 4
        ; group gi: bit1 = up now, bit0 = up next
        %if gi==3
        vmovk   zmm0, 0.200
        %elif gi==0
        vmovk   zmm0, -0.105
        %elif gi==1
        vmovk   zmm0, -0.105
        vma231k zmm0, zmm30, 0.305
        %else
        vmovk   zmm0, 0.200
        vma231k zmm0, zmm30, -0.305
        %endif
        vmovaps zmm29, zmm0                     ; slope
        vmovaps zmm1, Z(oy)
        vsubps  zmm1, zmm1, Z(vyf)
        vmulps  zmm1, zmm1, zmm0
        vsubps  zmm1, zmm1, Z(oz)
        vmovaps zmm2, Z(dz)
        vfnmadd231ps zmm2, zmm0, Z(dy)
        vdivps  zmm28, zmm1, zmm2               ; t
        vmovaps zmm3, Z(oy)
        vfmadd231ps zmm3, zmm28, Z(dy)
        vsubps  zmm27, zmm3, Z(vyf)             ; how far above the fell
        vmovaps zmm4, Z(ox)
        vfmadd231ps zmm4, zmm28, Z(dx)
        vmovaps zmm26, zmm4                     ; x
        vcmpk   k1, zmm28, gt, 0.5
        vcmpk   k1{k1}, zmm27, gt, 0.0
        vcmpk   k1{k1}, zmm27, lt, SHLEN
        vcmpps  k1{k1}, zmm28, Z(tb), 1
        kortestw k1, k1
        jz      .n%[gi]
        vmulk   zmm0, zmm27, 0.018479957        ; pi / SHLEN
        call    vsin
        vmulps  zmm25, zmm0, zmm31              ; swing here
        vaddk   zmm0, zmm26, 1024.0
        vfloor  zmm24, zmm0
        vmulps  zmm23, zmm28, [pxs]{1to16}      ; footprint
        vmulk   zmm23, zmm23, 0.5
        vmaxk   zmm23, zmm23, 0.40              ; never thinner than a pixel
%assign co -1
%rep 3
        vaddk   zmm1, zmm24, %[co].0
        vcvtps2dq zmm2, zmm1
        vpandd  zmm3, zmm2, [i15]{1to16}
        vpsrlvd zmm4, zmm16, zmm3
        vpsrlvd zmm5, zmm17, zmm3
        vptestmd k2{k1}, zmm4, [onei]{1to16}
        vptestmd k3{k1}, zmm5, [onei]{1to16}
        %if (gi & 2)==0
        kandnw  k2, k2, k1
        %endif
        %if (gi & 1)==0
        kandnw  k3, k3, k1
        %endif
        kandw   k2, k2, k3
        vpermps zmm6, zmm3, [vibT]
        vsubk   zmm1, zmm1, 1023.5
        vfmadd231ps zmm1, zmm6, zmm25
        vsubps  zmm1, zmm26, zmm1
        vdivps  zmm1, zmm1, zmm23               ; u
        vabs    zmm5, zmm1
        vcmpk   k2{k2}, zmm5, lt, 1.0
        vcmpps  k2{k2}, zmm28, Z(tb), 1
        korw    k5, k5, k2
        vmovaps Z(tb){k2}, zmm28
        vmovaps Z(sU){k2}, zmm1
        vmovaps Z(sM){k2}, zmm29
        vmovaps Z(uV){k2}, zmm27
        vmovdqa32 Z(sID){k2}, zmm2
        vmovk   zmm5, 0.40
        vdivps  zmm5, zmm5, zmm23
        vmovaps Z(gm){k2}, zmm5
%assign co co+1
%endrep

.n%[gi]:
%assign gi gi+1
%endrep
        kmovw   Z(kup), k5
        ret

; the pick on its way in, pushed up by the reed; and the reed. zmm-level state from the row.
laid:   ; reed face: back in the first 0.3 of the pick, waits, then beats
        vmovaps zmm0, Z(vph)
        vmulk   zmm1, zmm0, 3.3333333
        vsat    zmm1
        vmovaps zmm2, [ones]
        vsubps  zmm1, zmm2, zmm1
        vmulps  zmm1, zmm1, zmm1                ; 1..0 while it draws back
        vsubk   zmm3, zmm0, 0.55
        vmulk   zmm3, zmm3, 2.2222222
        vsat    zmm3
        vmulps  zmm3, zmm3, zmm3
        vsubps  zmm2, zmm2, zmm1
        vsubps  zmm2, zmm2, zmm3                ; 0 at the fell, 1 back
        vmovaps zmm4, Z(vyf)
        vma231k zmm4, zmm2, 30.0
        vaddk   zmm30, zmm4, 0.8                ; reed face y
        vaddk   zmm29, zmm4, 0.35               ; the pick
        ; ---- pick: circle in the y-z plane
        vsubk   zmm5, zmm0, 0.28
        vmulk   zmm5, zmm5, 4.0
        vsat    zmm5                            ; how far the shuttle has got
        vmulk   zmm5, zmm5, 1930.0
        vsubk   zmm5, zmm5, 965.0
        vmovaps zmm6, Z(oy)
        vsubps  zmm6, zmm6, zmm29
        vmovaps zmm7, Z(oz)
        vsubk   zmm7, zmm7, 0.05
        vmovaps zmm8, Z(dy)
        vmovaps zmm9, Z(dz)
        vmulps  zmm10, zmm8, zmm8
        vfmadd231ps zmm10, zmm9, zmm9
        vmulps  zmm11, zmm6, zmm8
        vfmadd231ps zmm11, zmm7, zmm9
        vdivps  zmm11, zmm11, zmm10
        vpxord  zmm12, zmm12, zmm12
        vsubps  zmm11, zmm12, zmm11             ; t of the nearest pass
        vmulps  zmm12, zmm6, zmm9
        vfnmadd231ps zmm12, zmm7, zmm8
        vrsqrt14ps zmm10, zmm10
        vmulps  zmm12, zmm12, zmm10
        vmulps  zmm13, zmm11, [pxs]{1to16}
        vmulk   zmm13, zmm13, 0.5
        vmaxk   zmm13, zmm13, 0.46
        vdivps  zmm12, zmm12, zmm13             ; u
        vabs    zmm14, zmm12
        vmovaps zmm15, Z(ox)
        vfmadd231ps zmm15, zmm11, Z(dx)         ; x there
        vmovaps zmm3, zmm15
        ; every other pick comes from the other side
        vcvtps2dq zmm2, Z(vpk)
        vptestmd k2, zmm2, [onei]{1to16}
        vpxord  zmm4, zmm4, zmm4
        vsubps  zmm15{k2}, zmm4, zmm15
        vabs    zmm4, zmm15
        vcmpps  k3, zmm15, zmm5, 1
        vcmpk   k3{k3}, zmm4, lt, 966.0
        vcmpk   k3{k3}, zmm14, lt, 1.0
        vcmpk   k3{k3}, zmm11, gt, 0.5
        vcmpps  k3{k3}, zmm11, Z(tb), 1
        kmovw   k5, Z(kup)
        kandnw  k5, k3, k5
        kmovw   Z(kup), k5
        kmovw   Z(khit+8+16+8), k3              ; klaid
        vmovaps Z(tb){k3}, zmm11
        vmovaps Z(sU){k3}, zmm12
        vpxord  zmm4, zmm4, zmm4
        vmovaps Z(sM){k3}, zmm4
        vmovaps Z(sS){k3}, zmm3
        vpaddk  zmm2, zmm2, 5009
        vmovdqa32 Z(sID){k3}, zmm2
        ; ---- reed: steel dents, one to two warps
        vsubps  zmm1, zmm30, Z(oy)
        vdivps  zmm1, zmm1, Z(dy)               ; t to its face
        vmovaps zmm2, Z(ox)
        vfmadd231ps zmm2, zmm1, Z(dx)
        vmovaps zmm3, Z(oz)
        vfmadd231ps zmm3, zmm1, Z(dz)           ; height up the dent
        vmulk   zmm4, zmm2, 0.5
        vfloor  zmm5, zmm4
        vsubps  zmm4, zmm4, zmm5
        vsubk   zmm4, zmm4, 0.5
        vabs    zmm4, zmm4                      ; 0.5 on a dent, 0 between
        vmovk   zmm6, 2.2                       ; depth of a dent
        vdivps  zmm6, zmm6, Z(dy)
        vmulps  zmm6, zmm6, Z(dx)
        vabs    zmm6, zmm6                      ; sideways travel past its depth
        vmulk   zmm6, zmm6, 0.5
        vaddk   zmm6, zmm6, 0.055
        vmulps  zmm7, zmm1, [pxs]{1to16}
        vmulk   zmm7, zmm7, 0.25                ; half a pixel in dents
        ; coverage 0..1: steel share of this pixel
        vaddps  zmm8, zmm4, zmm6
        vaddps  zmm8, zmm8, zmm7
        vsubk   zmm8, zmm8, 0.5
        vaddps  zmm9, zmm7, zmm7
        vmaxk   zmm9, zmm9, 0.01
        vdivps  zmm8, zmm8, zmm9
        vsat    zmm8
        vcmpk   k2, zmm1, gt, 0.5
        vcmpk   k2{k2}, zmm3, lt, 40.0
        vcmpk   k2{k2}, zmm3, gt, -14.0
        vcmpps  k2{k2}, zmm1, Z(tb), 1
        vmovaps zmm8{k2}{z}, zmm8
        vmulps  zmm8, zmm8, LN(reed)
        vmovaps Z(ivl), zmm8
        vmovaps Z(tcl), zmm1
        ; steel: brighter toward where the lamp sits, a soft bar of reflection
        vmulk   zmm9, zmm3, 0.045
        vmulps  zmm9, zmm9, zmm9
        vaddk   zmm9, zmm9, 1.0
        vdivps  zmm9, zmm6, zmm9
        vmovaps Z(Hx), zmm9
        vsubk   zmm9, zmm4, 0.465               ; the polished front edge
        vaddps  zmm9, zmm9, zmm7
        vaddps  zmm10, zmm7, zmm7
        vmaxk   zmm10, zmm10, 0.01
        vdivps  zmm9, zmm9, zmm10
        vsat    zmm9
        vmulk   zmm10, zmm3, 0.07
        vsubk   zmm10, zmm10, 0.8
        vmulps  zmm10, zmm10, zmm10
        vmulk   zmm10, zmm10, 3.0
        vaddk   zmm10, zmm10, 1.0
        vdivps  zmm9, zmm9, zmm10
        vmulps  zmm9{k2}{z}, zmm9, LN(reed)
        vmovaps Z(Hy), zmm9
        ret

; the hanging cloth: height at x = zmm8, y = zmm9. A slow swell runs up it all the time (wb, wq); once, a beat starts at the
; spine and travels out to both selvedges (wa, wp = 0..1.3). Pinned at the fell. -> zmm0. clobbers zmm1-7, 10-13
wave:   vabs    zmm10, zmm8
        vmulk   zmm10, zmm10, 0.00111           ; q: 0 at the spine, 1 at a wing tip
        vbroadcastss zmm11, [r14+L_wp*4]
        vma231k zmm11, zmm10, -0.24
        vsat    zmm11
        vmulk   zmm0, zmm11, 3.14159265
        call    vsincos
        vmulps  zmm12, zmm0, zmm0
        vmulps  zmm12, zmm12, zmm0
        vmulps  zmm12, zmm12, zmm1              ; sin^2(pi t) sin(2 pi t) / 2: up, down, still
        vmulps  zmm12, zmm12, zmm10
        vaddk   zmm13, zmm10, 0.35
        vmulps  zmm12, zmm12, zmm13
        vbroadcastss zmm13, [r14+L_wa*4]
        vmulps  zmm12, zmm12, zmm13
        vmulk   zmm0, zmm9, 0.0068
        vma231k zmm0, zmm8, 0.0021
        vbroadcastss zmm1, [r14+L_wq*4]
        vsubps  zmm0, zmm0, zmm1
        call    vsin
        vbroadcastss zmm1, [r14+L_wb*4]
        vfmadd231ps zmm12, zmm0, zmm1
        vmovaps zmm0, Z(vyf)
        vsubps  zmm0, zmm0, zmm9
        vmulk   zmm0, zmm0, 0.0022
        vsat    zmm0
        vsmooth zmm0, zmm1
        vmulps  zmm0, zmm0, zmm12
        ret
; ================================================================================ one row of the picture
row:    push    rbp
        mov     rbp, rsp
        sub     rsp, FO+256
        and     rsp, -64
        mov     r15, rsp
        mov     [r15+orsp], rbp
        mov     r14, [lane_ptr]
        mov     r12d, edi
        imul    rbx, rdi, W*4
        lea     rsi, [cmap]
        ; noise seed for this row and frame
        imul    eax, edi, 0x165667b1
        imul    ecx, [frame], 0x27d4eb2f
        xor     eax, ecx
        mov     [r15+ssy+4], eax
        xor     r13d, r13d
.px:    vpbroadcastd zmm0, r13d
        vpaddd  zmm0, zmm0, [rt_iotai]
        vcvtdq2ps zmm1, zmm0
        vmovaps Z(px), zmm1
        vpmulk  zmm0, zmm0, 0x9e3779b1
        vpxord  zmm0, zmm0, [r15+ssy+4]{1to16}
        call    vhash
        vmovdqa32 zmm8, zmm0
        vcvtsi2ss xmm2, xmm2, r12d
        vcvtsi2ss xmm3, xmm3, dword [frame]
        vmulss  xmm2, xmm2, [ign_y]
        vfmadd231ss xmm2, xmm3, [ign_f]
        vbroadcastss zmm2, xmm2
        vmovaps zmm0, Z(px)
        vma231k zmm2, zmm0, 0.06711056
        vfract  zmm2, zmm2, zmm3
        vmulk   zmm2, zmm2, 52.9829189
        vcvtdq2ps zmm3, zmm8
        vma231k zmm2, zmm3, 1.4e-10             ; a third of it is chance
        vfract  zmm2, zmm2, zmm3
        vmovaps Z(rnd), zmm2
        vpmulk  zmm0, zmm8, 0x2c1b3c6d
        call    vhashf
        vmovaps Z(grain_), zmm0
        vpxord  zmm0, zmm0, zmm0
        vmovaps Z(aR), zmm0
        vmovaps Z(aG), zmm0
        vmovaps Z(aB), zmm0
        vmovaps Z(aC), zmm0
        xor     r11d, r11d
        vcvttss2si eax, [r14+L_spp*4]
        mov     [r15+slim], eax
        mov     dword [r15+smov], 0
.sp:    mov     [r15+scnt], r11
        ; the first pass lays its samples over the open shutter; a second, where threads fly, falls half way between them
        mov     eax, r11d
        vmovaps zmm28, Z(rnd)
        vmovaps zmm29, Z(grain_)
        vcvttss2si ecx, [r14+L_spp*4]
        cmp     eax, ecx
        jb      .p1
        sub     eax, ecx
        vaddk   zmm28, zmm28, 0.5
        vaddk   zmm29, zmm29, 0.5
        vfract  zmm28, zmm28, zmm0
        vfract  zmm29, zmm29, zmm0
.p1:    vcvtsi2ss xmm30, xmm30, eax
        vbroadcastss zmm30, xmm30
        vbroadcastss zmm0, [jitx+r11*4]
        vaddps  zmm0, zmm0, Z(px)
        vsubps  zmm0, zmm0, [rt_w2]{1to16}
        vdivps  zmm0, zmm0, [rt_h2]{1to16}      ; sx
        vcvtsi2ss xmm1, xmm1, r12d
        vaddss  xmm1, xmm1, [jity+r11*4]
        vmovss  xmm2, [rt_h2]
        vsubss  xmm1, xmm2, xmm1
        vdivss  xmm1, xmm1, xmm2
        vbroadcastss zmm1, xmm1                 ; sy, up
        vbroadcastss zmm2, [r14+L_fx*4]
        vfmadd231ps zmm2, zmm0, LN(rx)
        vfmadd231ps zmm2, zmm1, LN(ux)
        vmovaps Z(dx), zmm2
        vbroadcastss zmm3, [r14+L_fy*4]
        vfmadd231ps zmm3, zmm0, LN(ry)
        vfmadd231ps zmm3, zmm1, LN(uy)
        vmovaps Z(dy), zmm3
        vbroadcastss zmm4, [r14+L_fz*4]
        vfmadd231ps zmm4, zmm0, LN(rz)
        vfmadd231ps zmm4, zmm1, LN(uz)
        vmovaps Z(dz), zmm4
        ; when, inside the open shutter
        vaddps  zmm5, zmm30, zmm28
        vdivps  zmm5, zmm5, LN(spp)
        vbroadcastss zmm6, [r14+L_ox*4]
        vfmadd231ps zmm6, zmm5, LN(vx)
        vmovaps Z(ox), zmm6
        vbroadcastss zmm7, [r14+L_oy*4]
        vfmadd231ps zmm7, zmm5, LN(vy)
        vmovaps Z(oy), zmm7
        vbroadcastss zmm8, [r14+L_oz*4]
        vfmadd231ps zmm8, zmm5, LN(vz)
        vmovaps Z(oz), zmm8
        vbroadcastss zmm9, [r14+L_T*4]
        vfmadd231ps zmm9, zmm5, LN(dT)
        vfloor  zmm10, zmm9
        vmovaps Z(vpk), zmm10
        vsubps  zmm9, zmm9, zmm10
        vmovaps Z(vph), zmm9
        vaddk   zmm10, zmm10, 0.5
        vmovaps Z(vyf), zmm10
        ; swing of a ringing thread at this instant: any phase, evenly over the samples
        vaddps  zmm0, zmm30, zmm29
        vdivps  zmm0, zmm0, LN(spp)
        vmulk   zmm0, zmm0, 6.2831853
        call    vsin
        vmovaps Z(rnd2), zmm0
        ; ---- the cloth
        vmovaps zmm16, Z(ox)
        vmovaps zmm17, Z(oy)
        vmovaps zmm18, Z(oz)
        vmovaps zmm19, Z(dx)
        vmovaps zmm20, Z(dy)
        vmovaps zmm21, Z(dz)
        vcmpk   k6, zmm21, lt, -0.004
        vmovk   zmm0, -0.004
        vminps  zmm0, zmm21, zmm0
        vmovaps zmm1, [ones]
        vdivps  zmm1, zmm1, zmm0
        vmovk   zmm2, 0.56
        vsubps  zmm2, zmm2, zmm18
        vmulps  zmm22, zmm2, zmm1               ; t at the top of the pile
        vmovk   zmm3, -0.60
        vsubps  zmm3, zmm3, zmm18
        vmulps  zmm23, zmm3, zmm1
        vsubps  zmm23, zmm23, zmm22
        ; footprint of a pixel on the cloth, and how much of it is too far to see threads
        vmulps  zmm4, zmm22, [pxs]{1to16}
        vabs    zmm5, zmm0
        vmaxk   zmm5, zmm5, 0.02
        vrsqrt14ps zmm5, zmm5
        vmulps  zmm4, zmm4, zmm5
        vmovaps Z(fp), zmm4
        vsubk   zmm4, zmm4, 0.45
        vmulk   zmm4, zmm4, 2.2
        vsat    zmm4
        vmovaps Z(wf), zmm4
        vmovaps zmm0, zmm17
        vfmadd231ps zmm0, zmm22, zmm20
        vcmpps  k5, zmm0, Z(vyf), 1             ; enters over cloth: only these need the walk
        kandw   k6, k6, k5
        cmp     dword [r14+L_wide*4], 0
        je      .near
        ; far camera: the cloth hangs, and moves
        vmovk   zmm2, 0.1
        vsubps  zmm2, zmm2, zmm18
        vmulps  zmm25, zmm2, zmm1
        vmovaps zmm26, zmm1
        mov     ecx, 4
.hang:  vmovaps zmm8, zmm16
        vfmadd231ps zmm8, zmm25, zmm19
        vmovaps zmm9, zmm17
        vfmadd231ps zmm9, zmm25, zmm20
        call    wave
        vsubps  zmm0, zmm0, zmm18
        vmulps  zmm25, zmm0, zmm26
        dec     ecx
        jnz     .hang
        vmovaps zmm8, zmm16
        vfmadd231ps zmm8, zmm25, zmm19
        vmovaps zmm9, zmm17
        vfmadd231ps zmm9, zmm25, zmm20
        vmovaps zmm27, zmm8
        vmovaps zmm28, zmm9
        call    wave
        vmovaps zmm29, zmm0
        vaddk   zmm8, zmm8, 8.0
        call    wave
        vsubps  zmm0, zmm0, zmm29
        vmulk   zmm0, zmm0, 0.125
        vmovaps Z(Wx), zmm0
        vsubk   zmm8, zmm8, 8.0
        vaddk   zmm9, zmm9, 8.0
        call    wave
        vsubps  zmm0, zmm0, zmm29
        vmulk   zmm0, zmm0, 0.125
        vmovaps Z(Wy), zmm0
        vabs    zmm0, zmm27
        vcmpk   k1, zmm21, lt, -0.004
        vcmpk   k1{k1}, zmm0, lt, 960.0
        vcmpps  k1{k1}, zmm28, Z(vyf), 1
        vmovaps zmm0, [ones]
        vmovaps Z(wf), zmm0
        jmp     .got
.near:  vbroadcastss zmm0, [r14+L_steps*4]
        vdivps  zmm23, zmm23, zmm0
        kxorw   k1, k1, k1
        vmovaps zmm25, zmm22                    ; t before
        vmovk   zmm26, 0.001                    ; clearance before
        vmovk   zmm27, -0.001
        vmovaps zmm28, zmm22                    ; t at the hit
        kortestw k6, k6
        jz      .got0
        vcvttss2si ecx, [r14+L_steps*4]
        inc     ecx
.march: vmovaps zmm0, zmm16
        vfmadd231ps zmm0, zmm22, zmm19
        vmovaps zmm1, zmm17
        vfmadd231ps zmm1, zmm22, zmm20
        call    hf
        vmovaps zmm1, zmm18
        vfmadd231ps zmm1, zmm22, zmm21
        vsubps  zmm1, zmm1, zmm0                ; clearance
        kandnw  k5, k1, k6
        vpxord  zmm2, zmm2, zmm2
        vcmpps  k4{k5}, zmm1, zmm2, 1
        vmovaps zmm28{k4}, zmm22
        vmovaps zmm27{k4}, zmm1
        kandnw  k5, k4, k5
        vmovaps zmm25{k5}, zmm22
        vmovaps zmm26{k5}, zmm1
        korw    k1, k1, k4
        kxorw   k5, k1, k6
        kortestw k5, k5
        jz      .mdone
        vaddps  zmm22, zmm22, zmm23
        dec     ecx
        jnz     .march
.mdone: vsubps  zmm0, zmm26, zmm27
        vdivps  zmm0, zmm26, zmm0
        vsubps  zmm1, zmm28, zmm25
        vfmadd231ps zmm25, zmm1, zmm0
.got0:
.got:   kmovw   Z(khit), k1
        vmovk   zmm0, 1.0e9
        vmovaps zmm0{k1}, zmm25
        vmovaps Z(tb), zmm0
        vfmadd213ps zmm19, zmm25, zmm16
        vfmadd213ps zmm20, zmm25, zmm17
        vmovaps Z(pX), zmm19
        vmovaps Z(pY), zmm20
        vmovaps zmm0, [ones]
        vmovaps Z(vSh), zmm0
        vmovaps Z(gm), zmm0
        xor     eax, eax
        mov     [r15+kax], eax
        mov     [r15+khit+2], ax
        mov     [r15+khit+32], ax
        vpxord  zmm0, zmm0, zmm0
        vmovaps Z(ivl), zmm0
        vmovaps Z(Hy), zmm0
        cmp     dword [r14+L_wide*4], 0
        jne     .kw
        vmovaps Z(Wx), zmm0
        vmovaps Z(Wy), zmm0
.kw:
        cmp     dword [r14+L_wide*4], 0
        jne     .nosurf
        kortestw k1, k1
        jz      .nosurf
        call    surf
        ; ---- does the lamp reach this point? walk toward it over the cloth
        vmovaps zmm16, Z(pX)
        vmovaps zmm17, Z(pY)
        vmovaps zmm18, Z(pZ)
        vmovaps zmm20, [ones]
%macro SHAD 2
        vmovaps zmm0, zmm16
        vbroadcastss zmm1, [r14+L_lx*4]
        vma231k zmm0, zmm1, %1
        vbroadcastss zmm2, [r14+L_ly*4]
        vmovaps zmm1, zmm17
        vma231k zmm1, zmm2, %1
        call    hf
        vbroadcastss zmm1, [r14+L_lz*4]
        vmulk   zmm1, zmm1, %1
        vaddps  zmm1, zmm1, zmm18
        vaddk   zmm1, zmm1, 0.02
        vsubps  zmm0, zmm0, zmm1
        vmulk   zmm0, zmm0, %2
        vmovaps zmm1, [ones]
        vsubps  zmm0, zmm1, zmm0
        vminps  zmm20, zmm20, zmm0
%endmacro
        SHAD    0.30, 7.0
        SHAD    0.75, 5.0
        SHAD    1.35, 3.6
        SHAD    2.30, 2.6
        vmaxk   zmm20, zmm20, 0.0
        vaddk   zmm0, zmm18, 0.62               ; and the light that is passed round is lost in the gaps
        vmulk   zmm0, zmm0, 1.5
        vsat    zmm0
        vmulk   zmm0, zmm0, 0.75
        vaddk   zmm0, zmm0, 0.25
        vmulps  zmm20, zmm20, zmm0
        vmovaps Z(vSh), zmm20
.nosurf:
        kmovw   k1, Z(khit)
        kortestw k1, k1
        jc      .noup                           ; all sixteen hit cloth
        call    upper
        call    laid
        vmovaps zmm0, Z(ivl)
        vcmpk   k4, zmm0, gt, 0.0
        kmovw   k1, Z(kup)
        kmovw   k2, Z(khit+32)
        korw    k4, k4, k1
        korw    k4, k4, k2
        kmovw   eax, k4
        vcvttss2si ecx, [r14+L_spp*4]
        cmp     [r15+slim], ecx
        jne     .nomov                          ; one second pass, not more
        cmp     dword [r14+L_wide*4], 0
        jne     .nomov
        or      [r15+smov], eax
.nomov:
        kmovw   k1, Z(kup)
        kmovw   k2, Z(khit+32)
        korw    k3, k1, k2
        kortestw k3, k3
        jz      .noup
        vmovaps zmm0, Z(tb)
        vmovaps zmm1, Z(ox)
        vfmadd231ps zmm1, zmm0, Z(dx)
        vmovaps Z(pX){k3}, zmm1
        vmovaps zmm1, Z(oy)
        vfmadd231ps zmm1, zmm0, Z(dy)
        vmovaps Z(pY){k3}, zmm1
        vmovaps Z(sS){k1}, zmm1
        vmulps  zmm2, zmm0, [pxs]{1to16}
        vmovaps Z(fp){k3}, zmm2
        vmovaps zmm3, Z(sU)
        vmovaps zmm4, [ones]
        vfnmadd231ps zmm4, zmm3, zmm3
        vmaxk   zmm4, zmm4, 0.0
        vsqrtps zmm4, zmm4
        vmovaps Z(sR){k3}, zmm4
        vmovaps zmm4, [ones]
        vmovaps Z(vSh){k3}, zmm4
        vmovk   zmm4, 0.34
        vmovaps Z(tw){k1}, zmm4
        vmovk   zmm4, -0.20
        vmovaps Z(tw){k2}, zmm4
        kmovw   k4, Z(kax)
        korw    k4, k4, k1
        kandnw  k4, k2, k4
        kmovw   Z(kax), k4
        kmovw   k4, Z(kgo)
        kandnw  k4, k3, k4
        kmovw   Z(kgo), k4
        vpandd  zmm5, zmm5, zmm5
        vmovdqa32 zmm5, Z(sID)
        vpandd  zmm5, zmm5, [i15]{1to16}
        ; how much light a warp of the shed catches: the lamp rakes over the lower sheet and finds the lifted one
        vpermps zmm6, zmm5, [actT]
        vmovaps zmm7, Z(sM)
        vmulps  zmm7, zmm7, Z(uV)
        vmulk   zmm7, zmm7, 0.16
        vaddk   zmm7, zmm7, 0.50
        vsat    zmm7
        vmulps  zmm6, zmm6, zmm7
        vaddk   zmm6, zmm6, 0.02
        vmovaps zmm0, Z(uV)
        vmulk   zmm0, zmm0, -0.022
        call    vexp
        vmulps  zmm6, zmm6, zmm0
        vmulps  zmm6, zmm6, Z(gm)
        vmulps  zmm6, zmm6, LN(upl)
        vmovaps Z(gm), zmm6
        vmovaps zmm7, [ones]
        kandnw  k4, k1, k1
        knotw   k4, k1
        vmovaps Z(gm){k4}, zmm7
        vpermps zmm0, zmm5, [dyeR]
        vmovaps Z(dR){k1}, zmm0
        vpermps zmm0, zmm5, [dyeG]
        vmovaps Z(dG){k1}, zmm0
        vpermps zmm0, zmm5, [dyeB]
        vmovaps Z(dB){k1}, zmm0
        vmovk   zmm0, 0.010
        vmovaps Z(dR){k2}, zmm0
        vmovk   zmm0, 0.016
        vmovaps Z(dG){k2}, zmm0
        vmovk   zmm0, 0.050
        vmovaps Z(dB){k2}, zmm0
        jmp     .lit
.noup:  cmp     dword [r14+L_wide*4], 0
        jne     .far
.lit:   call    shade
        call    hairs
        vmovaps zmm0, Z(gm)
        vmulps  zmm1, zmm0, Z(cR)
        vmovaps Z(cR), zmm1
        vmulps  zmm1, zmm0, Z(cG)
        vmovaps Z(cG), zmm1
        vmulps  zmm1, zmm0, Z(cB)
        vmovaps Z(cB), zmm1
.far:   kmovw   k1, Z(khit)
        vmovaps zmm0, Z(wf)
        vcmpk   k2{k1}, zmm0, gt, 0.0
        kortestw k2, k2
        jz      .nofar
        call    afar
        kmovw   k1, Z(khit)
        vmovaps zmm3, Z(wf)
        vmovaps zmm0, Z(cR)
        vmovaps zmm1, Z(nR)
        vsubps  zmm1, zmm1, zmm0
        vfmadd231ps zmm0{k1}, zmm1, zmm3
        vmovaps Z(cR), zmm0
        vmovaps zmm0, Z(cG)
        vmovaps zmm1, Z(nG)
        vsubps  zmm1, zmm1, zmm0
        vfmadd231ps zmm0{k1}, zmm1, zmm3
        vmovaps Z(cG), zmm0
        vmovaps zmm0, Z(cB)
        vmovaps zmm1, Z(nB)
        vsubps  zmm1, zmm1, zmm0
        vfmadd231ps zmm0{k1}, zmm1, zmm3
        vmovaps Z(cB), zmm0
.nofar: ; lanes that met nothing are the dark
        kmovw   k1, Z(khit)
        kmovw   k2, Z(kup)
        kmovw   k3, Z(khit+32)
        korw    k1, k1, k2
        korw    k1, k1, k3
        vmovaps zmm10{k1}{z}, Z(cR)
        vmovaps zmm11{k1}{z}, Z(cG)
        vmovaps zmm12{k1}{z}, Z(cB)
        ; the reed in front
        vmovaps zmm0, Z(ivl)
        vmovaps zmm1, [ones]
        vsubps  zmm1, zmm1, zmm0
        vmulps  zmm10, zmm10, zmm1
        vmulps  zmm11, zmm11, zmm1
        vmulps  zmm12, zmm12, zmm1
        vmulps  zmm0, zmm0, Z(Hx)
        vmulps  zmm0, zmm0, LN(li)
        vma231k zmm10, zmm0, 0.0045
        vma231k zmm11, zmm0, 0.0045
        vma231k zmm12, zmm0, 0.0055
        vmovaps zmm0, Z(Hy)
        vmulps  zmm0, zmm0, LN(li)
        vma231k zmm10, zmm0, 0.050
        vma231k zmm11, zmm0, 0.046
        vma231k zmm12, zmm0, 0.044
        vmovaps zmm0, zmm10
        vaddps  zmm0, zmm0, Z(aR)
        vmovaps Z(aR), zmm0
        vaddps  zmm0, zmm11, Z(aG)
        vmovaps Z(aG), zmm0
        vaddps  zmm0, zmm12, Z(aB)
        vmovaps Z(aB), zmm0
        ; circle of confusion
        vmovaps zmm0, Z(tb)
        vbroadcastss zmm1, [r14+L_foc*4]
        vmulk   zmm2, zmm1, 2.2
        vminps  zmm0, zmm0, zmm2
        vsubps  zmm3, zmm0, zmm1
        vdivps  zmm3, zmm3, zmm0
        vmulps  zmm3, zmm3, LN(ap)
        vabs    zmm3, zmm3
        vaddps  zmm3, zmm3, Z(aC)
        vmovaps Z(aC), zmm3
        mov     r11, [r15+scnt]
        inc     r11d
        cmp     r11d, [r15+slim]
        jb      .sp
        cmp     dword [r15+smov], 0
        je      .fin
        mov     dword [r15+smov], 0
        shl     dword [r15+slim], 1
        jmp     .sp
.fin:   vcvtsi2ss xmm1, xmm1, dword [r15+slim]
        vbroadcastss zmm1, xmm1
        vmovaps zmm0, [ones]
        vdivps  zmm0, zmm0, zmm1
        vmulps  zmm1, zmm0, LN(fade)
        lea     rax, [fbR]
        add     rax, rbx
        vmulps  zmm2, zmm1, Z(aR)
        vmovups [rax+r13*4], zmm2
        vmulps  zmm2, zmm1, Z(aG)
        vmovups [rax+r13*4+PIX*4], zmm2
        vmulps  zmm2, zmm1, Z(aB)
        vmovups [rax+r13*4+PIX*8], zmm2
        vmulps  zmm2, zmm0, Z(aC)
        vmulps  zmm2, zmm2, [cocs]{1to16}
        lea     rax, [cocb]
        add     rax, rbx
        vmovups [rax+r13*4], zmm2
        add     r13d, 16
        cmp     r13d, W
        jb      .px
        mov     rsp, [r15+orsp]
        pop     rbp
        ret

%include "thread/lens.inc"

film_draw:
        mov     r14, [lane_ptr]
        ; the sixteen voices, side by side
        xor     eax, eax
.v:     mov     ecx, eax
        shl     ecx, 1
        vmovss  xmm0, [r14+rcx*4+L_vib0*4]
        lea     rdx, [vibT]
        vmovss  [rdx+rax*4], xmm0
        vmovss  xmm0, [r14+rcx*4+L_act0*4]
        lea     rdx, [actT]
        vmovss  [rdx+rax*4], xmm0
        inc     eax
        cmp     eax, 16
        jb      .v
        vmovss  xmm0, [r14+L_rx*4]
        vmulss  xmm0, xmm0, xmm0
        vmovss  xmm1, [r14+L_ry*4]
        vfmadd231ss xmm0, xmm1, xmm1
        vmovss  xmm1, [r14+L_rz*4]
        vfmadd231ss xmm0, xmm1, xmm1
        vsqrtss xmm0, xmm0, xmm0
        vdivss  xmm0, xmm0, [rt_h2]
        vmovss  [pxs], xmm0
        vmovss  xmm0, [rt_h2]
        vdivss  xmm0, xmm0, [f540]
        vmovss  [cocs], xmm0
        PFOR    row, H
        mov     r14, [lane_ptr]
        vmovss  xmm0, [r14+L_ap*4]
        vucomiss xmm0, [rt_zero]
        je      .nd
        call    lens
.nd:    ret
film_step: ret
; ================================================================================ reading the card
film_init:
        mov     rax, [score_base]
        mov     ecx, [rax+32]
        lea     rcx, [rax+rcx]
        mov     [liftb], rcx
        mov     ecx, [rax+36]
        lea     rcx, [rax+rcx]
        mov     [weftc], rcx
        mov     ecx, [rax+40]
        lea     r12, [rax+rcx]                  ; birds: p, x, length, dye, velocity, size
        mov     r13d, [rax+48]
.bird:  test    r13d, r13d
        jz      .birds
        call    bird_
        add     r12, 24
        dec     r13d
        jmp     .bird
.birds: ; lifts
        xor     ebx, ebx
.lr:    mov     rax, [liftb]
        mov     eax, [rax+rbx*4]
        kmovw   k1, eax
        vpmovm2b xmm0, k1
        vpandd  xmm0, xmm0, [b1]
        mov     eax, ebx
        add     eax, 8
        shl     rax, 11
        lea     rdi, [cmap]
        lea     rdi, [rdi+rax+64]
        mov     ecx, 1920/16
.lc:    vpord   xmm1, xmm0, [rdi]
        vmovdqu [rdi], xmm1
        add     rdi, 16
        dec     ecx
        jnz     .lc
        inc     ebx
        cmp     ebx, NPICK
        jb      .lr
        ; the bow of every float: along the picks for weft and brocade, then up the warps
        mov     ebx, 8                          ; row
.fr:    mov     rsi, rbx
        shl     rsi, 11
        lea     rdi, [fmap]
        lea     rdi, [rdi+rsi*2]
        lea     rax, [cmap]
        add     rsi, rax
        mov     ecx, 64
.fx:    movzx   eax, byte [rsi+rcx]             ; what is on top here
        cmp     eax, 1
        je      .fsk
        and     eax, 6
        mov     edx, ecx
.fe:    inc     edx
        cmp     edx, 1984
        jae     .fd
        movzx   r8d, byte [rsi+rdx]
        cmp     r8d, 1
        je      .fd
        and     r8d, 6
        cmp     r8d, eax
        je      .fe
.fd:    mov     r9d, 2
        call    bow
        mov     ecx, edx
        jmp     .fc
.fsk:   inc     ecx
.fc:    cmp     ecx, 1984
        jb      .fx
        inc     ebx
        cmp     ebx, NPICK+8
        jb      .fr
        mov     ebx, 64
.wc:    lea     rsi, [cmap+rbx]
        lea     rdi, [fmap+rbx*2]
        mov     ecx, 8
.wx:    mov     rax, rcx
        shl     rax, 11
        cmp     byte [rsi+rax], 1
        jne     .wsk
        mov     edx, ecx
.we:    inc     edx
        cmp     edx, NPICK+8
        jae     .wd
        add     rax, STR
        cmp     byte [rsi+rax], 1
        je      .we
.wd:    mov     r9d, STR*2
        call    bow
        mov     ecx, edx
        jmp     .wn
.wsk:   inc     ecx
.wn:    cmp     ecx, NPICK+8
        jb      .wx
        inc     ebx
        cmp     ebx, 1984
        jb      .wc
        ; pyramid, level 1: four crossings to a cell
        lea     r8, [lut]
        xor     eax, eax
.lu:    mov     ecx, eax                        ; voice<<3 | code
        mov     edx, eax
        shr     edx, 3
        and     ecx, 7
        xor     r9d, r9d
        test    ecx, 6
        jnz     .lb
        test    ecx, 1
        jz      .ls
        lea     r10, [grp]
        movzx   ecx, byte [r10+rdx]
        jmp     .lp
.lb:    shr     ecx, 1
        add     ecx, 4
.lp:    shl     ecx, 3
        mov     r9d, 63
        shl     r9, cl
.ls:    mov     [r8+rax*8], r9
        inc     eax
        cmp     eax, 128
        jb      .lu
        lea     rdi, [mips]
        lea     rsi, [cmap]
        xor     ebx, ebx
.m1r:   xor     ebp, ebp
.m1c:   xor     edx, edx
%assign c 0
%rep 2
        lea     ecx, [ebp*2+c]
        and     ecx, 15
        shl     ecx, 3
        movzx   eax, byte [rsi+rbp*2+c]
        or      eax, ecx
        add     rdx, [r8+rax*8]
        movzx   eax, byte [rsi+rbp*2+c+STR]
        or      eax, ecx
        add     rdx, [r8+rax*8]
%assign c c+1
%endrep
        mov     [rdi], rdx
        add     rdi, 8
        inc     ebp
        cmp     ebp, STR/2
        jb      .m1c
        add     rsi, STR*2
        inc     ebx
        cmp     ebx, ROWS/2
        jb      .m1r
        ; levels 2..6
        lea     rsi, [mips]                     ; rdi already past level 1
        mov     r8d, STR/2                      ; width of the finer level
        mov     r9d, ROWS/2
        mov     r10d, 2
        lea     r11, [mipoz]
        mov     dword [r11+4], 0
.ml:    mov     rax, rdi
        lea     rcx, [mips]
        sub     rax, rcx
        shr     rax, 3
        mov     [r11+r10*4], eax
        mov     rax, rsi
        shr     r9d, 1
        mov     ecx, r9d
.my:    mov     edx, r8d
        shr     edx, 1
        mov     rbx, rax
.mx:    vpmovzxbw xmm0, [rbx]
        vpmovzxbw xmm1, [rbx+8]
        vpaddw  xmm0, xmm0, xmm1
        lea     rbp, [rbx+r8*8]
        vpmovzxbw xmm1, [rbp]
        vpaddw  xmm0, xmm0, xmm1
        vpmovzxbw xmm1, [rbp+8]
        vpaddw  xmm0, xmm0, xmm1
        vpaddw  xmm0, xmm0, [w2]
        vpsrlw  xmm0, xmm0, 2
        vpackuswb xmm0, xmm0, xmm0
        vmovq   [rdi], xmm0
        add     rdi, 8
        add     rbx, 16
        dec     edx
        jnz     .mx
        lea     rax, [rax+r8*8]
        lea     rax, [rax+r8*8]
        dec     ecx
        jnz     .my
        lea     rcx, [mips]
        mov     eax, [r11+r10*4]
        lea     rsi, [rcx+rax*8]
        shr     r8d, 1
        inc     r10d
        cmp     r10d, 7
        jb      .ml
        ; stock
        mov     dword [rt_exposure], __?float32?__(1.0)
        ret
        [section .rodata]
        align 16
b1:     times 16 db 1
w2:     times 8 dw 2
        __?SECT?__
        [section .bss]
        alignb 64
lut:    resq 128
        __?SECT?__
; bow one float: crossings ecx..edx-1 of the line at rdi, r9 bytes apart
bow:    push    rbx
        push    rdx
        mov     r10d, edx
        sub     r10d, ecx                       ; length
        xor     r8d, r8d                        ; this crossing's near edge
        mov     rax, rcx
        imul    rax, r9
        lea     r11, [rdi+rax]
.l:     call    .edge
        mov     [r11], al
        inc     r8d
        call    .edge
        mov     [r11+1], al
        add     r11, r9
        cmp     r8d, r10d
        jb      .l
        pop     rdx
        pop     rbx
        ret
.edge:  mov     eax, r8d                        ; 128 + 42*(max(0, 3 - far) - max(0, 3 - near))
        mov     ebx, 3
        sub     ebx, eax
        mov     edx, 0
        cmovs   ebx, edx
        mov     eax, 3
        sub     eax, r10d
        add     eax, r8d
        cmovs   eax, edx
        sub     eax, ebx
        imul    eax, eax, 42
        add     eax, 128
        ret
; one bird, both sides of the centre line. r12 -> its record
bird_:  push    r13
        sub     rsp, 8
        vmovss  xmm0, [r12+8]
        vmaxss  xmm0, xmm0, [b4]
        vbroadcastss zmm20, xmm0                ; h
        vmulss  xmm1, xmm0, [b145]
        vmulss  xmm1, xmm1, [r12+20]
        vbroadcastss zmm21, xmm1                ; half span
        vcvttss2si r8d, [r12+12]
        add     r8d, r8d                        ; code << 1
        vpbroadcastd zmm22, r8d
        vcvttss2si r9d, xmm1
        inc     r9d                             ; reach across
        vmulss  xmm2, xmm0, [b06]
        vcvttss2si r10d, xmm2
        inc     r10d                            ; reach along
        vmulss  xmm3, xmm0, [rt_half]
        vaddss  xmm3, xmm3, [r12]
        vcvttss2si r11d, xmm3
        add     r11d, 8                         ; middle row
        mov     ebx, -1                         ; side
.side:  vmovss  xmm4, [r12+4]
        vmulss  xmm4, xmm4, [b860]
        vaddss  xmm4, xmm4, [b8]
        vcvtsi2ss xmm5, xmm5, ebx
        vmulss  xmm4, xmm4, xmm5
        vcvttss2si edx, xmm4
        add     edx, 1024                       ; middle column
        mov     r13d, r10d
        neg     r13d
.r:     mov     eax, r11d
        add     eax, r13d
        cmp     eax, 8
        jl      .nr
        cmp     eax, NPICK+8
        jge     .nr
        vcvtsi2ss xmm6, xmm6, r13d
        vdivss  xmm6, xmm6, xmm0
        vbroadcastss zmm23, xmm6                ; y along the bird
        mov     ecx, r9d
        neg     ecx
.c:     vpbroadcastd zmm24, ecx
        vpaddd  zmm24, zmm24, [rt_iotai]
        vcvtdq2ps zmm25, zmm24
        vdivps  zmm26, zmm25, zmm21
        vabs    zmm26, zmm26                    ; w
        vmovaps zmm27, [ones]
        vsubps  zmm27, zmm27, zmm26
        vcmpk   k1, zmm27, gt, 0.0
        vmaxk   zmm27, zmm27, 1.0e-4
        vmovaps zmm28, zmm0
        vmovaps zmm0, zmm27
        vmovk   zmm1, 0.6
        call    vpow
        vmulk   zmm27, zmm0, 0.17
        vaddk   zmm27, zmm27, 0.02              ; half the chord
        vmovaps zmm0, zmm28
        vmulk   zmm2, zmm26, -1.15
        vaddk   zmm2, zmm2, 0.62
        vmulps  zmm2, zmm2, zmm26
        vaddk   zmm2, zmm2, 0.12
        vsubps  zmm2, zmm23, zmm2
        vabs    zmm2, zmm2
        vcmpps  k1{k1}, zmm2, zmm27, 1          ; wings
        vdivps  zmm3, zmm25, zmm21
        vmulk   zmm3, zmm3, 8.3333
        vmulps  zmm3, zmm3, zmm3
        vsubk   zmm4, zmm23, 0.03
        vmulk   zmm4, zmm4, 2.381
        vfmadd231ps zmm3, zmm4, zmm4
        vcmpk   k2, zmm3, lt, 1.0               ; body
        vaddk   zmm3, zmm23, 0.20
        vmulk   zmm3, zmm3, 0.55
        vaddps  zmm3, zmm3, zmm26
        vsubk   zmm3, zmm3, 0.05
        vabs    zmm3, zmm3
        vcmpk   k3, zmm3, lt, 0.06
        vcmpk   k3{k3}, zmm23, lt, -0.20
        vcmpk   k3{k3}, zmm23, gt, -0.56        ; the fork
        korw    k1, k1, k2
        korw    k1, k1, k3
        ; ties: every eighth warp binds the float down, stepping by three
        vpbroadcastd zmm5, edx
        vpaddd  zmm5, zmm5, zmm24
        imul    edi, eax, 3
        vpbroadcastd zmm6, edi
        vpaddd  zmm6, zmm6, zmm5
        vptestmd k4{k1}, zmm6, [i7]{1to16}
        kmovw   k1, k4
        vpcmpgtd k1{k1}, zmm5, [i63]{1to16}
        vpcmpgtd k4{k1}, zmm5, [i1983]{1to16}
        kandnw  k1, k4, k1
        mov     rdi, rax
        shl     rdi, 11
        lea     rsi, [cmap]
        add     rdi, rsi
        movsxd  rsi, edx
        add     rdi, rsi
        movsxd  rsi, ecx
        vpmovdb [rdi+rsi]{k1}, zmm22
        add     ecx, 16
        cmp     ecx, r9d
        jle     .c
.nr:    inc     r13d
        cmp     r13d, r10d
        jle     .r
        add     ebx, 2
        cmp     ebx, 1
        jle     .side
        add     rsp, 8
        pop     r13
        ret
        [section .rodata]
        align 4
f540:   dd 540.0
ign_y:  dd 0.00583715
ign_f:  dd 0.6180339
b4:     dd 4.0
b145:   dd 1.45
b06:    dd 0.6
b860:   dd 860.0
b8:     dd 8.0
i7:     dd 7
i63:    dd 63
i1983:  dd 1983
        __?SECT?__

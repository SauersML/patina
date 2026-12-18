; floor.inc - the floor, one stone at a time. Baked into the shot's window whenever the shot changes.
%include "water/build/places.inc"                       ; the five discs: PLX/PLY 0..4
%macro FRAME 1                                          ; aligned locals: V(n) is a zmm slot
        push    rbp
        mov     rbp, rsp
        sub     rsp, (%1)*64+64
        and     rsp, -64
%endmacro
%macro UNFRAME 0
        mov     rsp, rbp
        pop     rbp
%endmacro
%define V(n) [rsp+64*(n)]
        section .rodata
        align 4
%macro PT 1
        dd PLX%1, PLY%1
%endmacro
plc:    PT 0
        PT 1
        PT 2
        PT 3
        PT 4
ktwi:   dd 0.000244140625
        section .text
; lerp the albedo in V(20..22) to a constant colour by zmm0
%macro TOCOL 4                                          ; mask reg, r, g, b
        vmovk   zmm4, %2
        vsubps  zmm4, zmm4, V(20)
        vfmadd213ps zmm4, %1, V(20)
        vmovaps V(20), zmm4
        vmovk   zmm4, %3
        vsubps  zmm4, zmm4, V(21)
        vfmadd213ps zmm4, %1, V(21)
        vmovaps V(21), zmm4
        vmovk   zmm4, %4
        vsubps  zmm4, zmm4, V(22)
        vfmadd213ps zmm4, %1, V(22)
        vmovaps V(22), zmm4
%endmacro
%macro SCALEC 1
        vmulps  zmm4, %1, V(20)
        vmovaps V(20), zmm4
        vmulps  zmm4, %1, V(21)
        vmovaps V(21), zmm4
        vmulps  zmm4, %1, V(22)
        vmovaps V(22), zmm4
%endmacro
%macro NOISE2 4                                         ; freqx, freqy, ox, oy on V(0),V(1) -> zmm0
        vmovaps zmm0, V(0)
        vmovaps zmm1, V(1)
        vmulk   zmm0, zmm0, %1
        vmulk   zmm1, zmm1, %2
        vaddk   zmm0, zmm0, %3
        vaddk   zmm1, zmm1, %4
%endmacro
tex_row:
        FRAME   40
        mov     r12, rdi
        vmovss  xmm0, [fww]
        vmulss  xmm0, xmm0, [ktwi]
        vbroadcastss zmm31, xmm0                        ; metres per texel
        vcvtsi2ss xmm1, xmm1, edi
        vaddss  xmm1, xmm1, [rt_half]
        vfmadd213ss xmm1, xmm0, [fwy]
        vbroadcastss zmm30, xmm1
        vabs    zmm30, zmm30
        vmovk   zmm0, 3.6
        vsubps  zmm0, zmm0, zmm30
        vminps  zmm30, zmm30, zmm0
        xor     ebx, ebx
.x:     BCI     zmm0, ebx
        vcvtdq2ps zmm0, zmm0
        vaddk   zmm0, zmm0, 0.5
        vfmadd213ps zmm0, zmm31, [fwx]{1to16}
        vabs    zmm0, zmm0
        vmovk   zmm1, 6.4
        vsubps  zmm1, zmm1, zmm0
        vminps  zmm0, zmm0, zmm1
        vmovaps V(0), zmm0
        vmovaps V(1), zmm30
        ; the hand wanders: warp by a few millimetres
        NOISE2  3.1, 3.1, 11.0, 5.0
        call    n2
        vmovaps V(2), zmm0
        NOISE2  3.1, 3.1, 41.0, 25.0
        call    n2
        vmulk   zmm17, zmm0, 0.012
        vaddps  zmm17, zmm17, V(1)
        vmovaps zmm16, V(2)
        vmulk   zmm16, zmm16, 0.012
        vaddps  zmm16, zmm16, V(0)
        ; ---- wave-scales: circles of radius .2 in rows .1 apart, each row laid over the one behind
        vmulk   zmm18, zmm17, 10.0
        vaddk   zmm18, zmm18, 2.0
        vfloor  zmm18, zmm18                            ; farthest candidate row
        vpxord  zmm20, zmm20, zmm20                     ; dx
        vpxord  zmm21, zmm21, zmm21                     ; dy
        vpxord  zmm22, zmm22, zmm22                     ; id
        mov     ecx, 5
.fan:   vmulk   zmm0, zmm18, 0.1
        vsubps  zmm1, zmm17, zmm0                       ; dy
        vmulk   zmm2, zmm18, 0.5
        vfloor  zmm3, zmm2
        vsubps  zmm2, zmm2, zmm3                        ; 0 or .5
        vmulk   zmm2, zmm2, 0.4
        vsubps  zmm3, zmm16, zmm2
        vmulk   zmm4, zmm3, 2.5
        vrndscaleps zmm4, zmm4, 0
        opk3    vfnmadd231ps, zmm3, zmm4, 0.4           ; dx
        vmulps  zmm5, zmm3, zmm3
        vfmadd231ps zmm5, zmm1, zmm1
        vcmpk   k1, zmm5, lt, 0.04
        vmovaps zmm20{k1}, zmm3
        vmovaps zmm21{k1}, zmm1
        vmulk   zmm6, zmm18, 37.0
        vaddps  zmm22{k1}, zmm6, zmm4
        vsubk   zmm18, zmm18, 1.0
        dec     ecx
        jnz     .fan
        ; ---- the discs
        vmovk   zmm23, 85.0                             ; rings per metre (11.8 mm stones)
        kxorw   k2, k2, k2
        lea     rsi, [plc]
        mov     ecx, 5
.disc:  vsubps  zmm3, zmm16, [rsi]{1to16}
        vsubps  zmm1, zmm17, [rsi+4]{1to16}
        vmulps  zmm5, zmm3, zmm3
        vfmadd231ps zmm5, zmm1, zmm1
        vcmpk   k1, zmm5, lt, 0.00256036
        korw    k2, k2, k1
        vmovaps zmm20{k1}, zmm3
        vmovaps zmm21{k1}, zmm1
        add     rsi, 8
        dec     ecx
        jnz     .disc
        vmovk   zmm0, 110.0                             ; smaller stones, 9.1 mm
        vmovaps zmm23{k2}, zmm0
        kmovw   r13d, k2
        ; ---- ring, place on the ring
        vmulps  zmm0, zmm20, zmm20
        vfmadd231ps zmm0, zmm21, zmm21
        vsqrtps zmm24, zmm0                             ; rho
        vmulps  zmm25, zmm24, zmm23
        vfloor  zmm26, zmm25                            ; ring k
        vmovaps zmm0, zmm21
        vmovaps zmm1, zmm20
        call    vatan2
        vmulk   zmm0, zmm0, 0.15915494309
        vaddk   zmm0, zmm0, 0.5                         ; 0..1 round the ring
        vaddk   zmm1, zmm26, 0.5
        vmulk   zmm1, zmm1, 5.9
        vrndscaleps zmm1, zmm1, 0
        vmaxk   zmm1, zmm1, 3.0                         ; stones on this ring
        vmovaps zmm27, zmm1
        vmulk   zmm2, zmm26, 0.377
        vaddps  zmm2, zmm2, zmm22
        vfmadd213ps zmm0, zmm1, zmm2
        vfloor  zmm28, zmm0
        vsubps  zmm29, zmm0, zmm28                      ; u 0..1
        ; id of the stone
        vcvtps2dq zmm0, zmm28
        vpmulk  zmm0, zmm0, 0x27d4eb2f
        vcvtps2dq zmm1, zmm26
        vpmulk  zmm1, zmm1, 0x165667b1
        vpaddd  zmm0, zmm0, zmm1
        vcvtps2dq zmm1, zmm22
        vpmulk  zmm1, zmm1, 0x9e3779b1
        vpaddd  zmm0, zmm0, zmm1
        call    vhash
        vmovdqa32 V(3), zmm0
        call    vhash
        vmovdqa32 V(4), zmm0
        call    vu2f
        vmovaps V(5), zmm0                              ; h2
        vmovdqa32 zmm0, V(3)
        call    vu2f
        vmovaps V(6), zmm0                              ; h1
        vmovdqa32 zmm0, V(4)
        call    vhashf
        vmovaps V(7), zmm0                              ; h3
        ; size: width of the stone along the ring, metres
        vaddk   zmm0, zmm26, 0.5
        vmulk   zmm0, zmm0, 6.2831853
        vdivps  zmm0, zmm0, zmm23
        vdivps  zmm0, zmm0, zmm27                       ; width
        vsubk   zmm1, zmm29, 0.5
        vmulps  zmm1, zmm1, zmm0                        ; u, m
        vmulk   zmm0, zmm0, 0.5
        vmovk   zmm3, 0.5
        vdivps  zmm3, zmm3, zmm23                       ; half ring
        vsubps  zmm2, zmm25, zmm26
        vsubk   zmm2, zmm2, 0.5
        vdivps  zmm2, zmm2, zmm23                       ; v, m
        vmovaps V(8), zmm1
        vmovaps V(9), zmm2
        ; chipped outline
        vmovaps V(10), zmm0
        vmovaps V(11), zmm3
        NOISE2  260.0, 260.0, 0.5, 0.25
        call    n2
        vmovaps V(12), zmm0
        vmovaps zmm4, V(5)
        vmulk   zmm4, zmm4, 0.0008
        vaddk   zmm4, zmm4, 0.0009                      ; half joint
        vma231k zmm4, zmm0, 0.0009
        vmovaps zmm1, V(8)
        vabs    zmm1, zmm1
        vmovaps zmm2, V(9)
        vabs    zmm2, zmm2
        vsubps  zmm1, zmm1, V(10)
        vsubps  zmm2, zmm2, V(11)
        vaddps  zmm1, zmm1, zmm4
        vaddps  zmm2, zmm2, zmm4
        vaddk   zmm1, zmm1, 0.0016
        vaddk   zmm2, zmm2, 0.0016
        vpxord  zmm5, zmm5, zmm5
        vmaxps  zmm6, zmm1, zmm2
        vminps  zmm6, zmm6, zmm5
        vmaxps  zmm1, zmm1, zmm5
        vmaxps  zmm2, zmm2, zmm5
        vmulps  zmm1, zmm1, zmm1
        vfmadd231ps zmm1, zmm2, zmm2
        vsqrtps zmm1, zmm1
        vaddps  zmm1, zmm1, zmm6
        vsubk   zmm1, zmm1, 0.0016                      ; signed distance to the stone's edge
        vmovaps V(13), zmm1
        ; ---- what colour was chosen for it
        vmovk   zmm0, 0.560
        vmovaps V(20), zmm0
        vmovk   zmm0, 0.505
        vmovaps V(21), zmm0
        vmovk   zmm0, 0.405
        vmovaps V(22), zmm0
        vpxord  zmm19, zmm19, zmm19                     ; gold
        vmovk   zmm3, 1.0
        knotw   k2, k2
        ; a fan's pale middle is one of two limestones
        vcvtps2dq zmm0, zmm22
        call    vhashf
        vmulk   zmm0, zmm0, 0.55
        TOCOL   zmm0, 0.47, 0.455, 0.40
        vcmpps  k1{k2}, zmm26, [k16f]{1to16}, 13        ; outline: slate
        vmovaps zmm0{k1}{z}, zmm3
        TOCOL   zmm0, 0.085, 0.120, 0.125
        vcmpps  k1{k2}, zmm26, [k12f]{1to16}, 0         ; one thin line of ochre
        vmovaps zmm0{k1}{z}, zmm3
        TOCOL   zmm0, 0.40, 0.235, 0.105
        vcmpps  k1{k2}, zmm26, [k3f]{1to16}, 1          ; the eye of the scale: brick
        vmovaps zmm0{k1}{z}, zmm3
        TOCOL   zmm0, 0.33, 0.150, 0.085
        ; one stone in nine came from another heap
        vmovaps zmm1, V(7)
        vcmpk   k1, zmm1, lt, 0.11
        kandw   k1, k1, k2
        vmovk   zmm0, 0.6
        vmovaps zmm0{k1}{z}, zmm0
        TOCOL   zmm0, 0.30, 0.285, 0.235
        ; tone of the single stone
        vmovaps zmm0, V(6)
        vmulk   zmm0, zmm0, 0.42
        vaddk   zmm0, zmm0, 0.80
        SCALEC  zmm0
        vmovaps zmm0, V(5)                              ; and its warmth
        vsubk   zmm0, zmm0, 0.5
        vmulk   zmm0, zmm0, 0.16
        vmovk   zmm1, 1.0
        vaddps  zmm2, zmm1, zmm0
        vmulps  zmm2, zmm2, V(20)
        vmovaps V(20), zmm2
        vsubps  zmm2, zmm1, zmm0
        vmulps  zmm2, zmm2, V(22)
        vmovaps V(22), zmm2
        ; discs: gold inside, slate rim
        knotw   k2, k2
        vcmpps  k1{k2}, zmm26, [k4f]{1to16}, 1
        vmovaps zmm19{k1}, zmm3
        vcmpps  k1{k2}, zmm26, [k4f]{1to16}, 13
        vmovaps zmm0{k1}{z}, zmm3
        TOCOL   zmm0, 0.060, 0.075, 0.075
        vmovaps zmm1, V(6)
        vmulk   zmm1, zmm1, 0.35
        vaddk   zmm1, zmm1, 0.65
        vmulps  zmm0, zmm19, zmm1
        TOCOL   zmm19, 0.20, 0.128, 0.046
        ; tilt: no stone lies quite level
        vmovaps zmm0, V(6)
        vsubk   zmm0, zmm0, 0.5
        vmulps  zmm0, zmm0, V(8)
        vmovaps zmm1, V(7)
        vsubk   zmm1, zmm1, 0.5
        vfmadd231ps zmm0, zmm1, V(9)
        vmulk   zmm0, zmm0, 46.0
        vaddk   zmm0, zmm0, 1.0
        SCALEC  zmm0
        ; grain of the stone
        NOISE2  900.0, 700.0, 0.0, 0.0
        call    n2
        vmovaps V(14), zmm0
        NOISE2  130.0, 170.0, 3.0, 7.0
        mov     eax, 3
        call    f2
        vmulk   zmm0, zmm0, 0.42
        vmovaps zmm1, V(14)
        vma231k zmm0, zmm1, 0.16
        vaddk   zmm0, zmm0, 1.0
        SCALEC  zmm0
        ; wear and silt, large
        NOISE2  2.3, 2.6, 1.7, 8.3
        mov     eax, 5
        call    f2
        vmovaps V(15), zmm0
        ; lost stones where it is worn
        vmulk   zmm1, zmm0, 0.10
        vaddk   zmm1, zmm1, 0.012
        vmovaps zmm2, V(7)
        vmovk   zmm3, 1.0
        vsubps  zmm2, zmm3, zmm2
        vcmpps  k1, zmm2, zmm1, 1
        vptestnmd k3, zmm19, zmm19
        kandw   k1, k1, k3
        ; stone coverage from the distance
        vmovaps zmm0, V(13)
        vmulk   zmm0, zmm0, -1100.0
        vaddk   zmm0, zmm0, 0.35
        vsat    zmm0
        vpxord  zmm0{k1}, zmm0, zmm0                    ; k1: gone
        vmovaps V(16), zmm0
        vmovk   zmm1, 1.0
        vsubps  zmm0, zmm1, zmm0
        vmulk   zmm0, zmm0, 0.92
        TOCOL   zmm0, 0.150, 0.130, 0.098               ; mortar
        vmulps  zmm19, zmm19, V(16)
        ; edges of the stone catch shade
        vmovaps zmm0, V(13)
        vmulk   zmm0, zmm0, 520.0
        vaddk   zmm0, zmm0, 1.0
        vsat    zmm0
        vmulk   zmm0, zmm0, -0.28
        vaddk   zmm0, zmm0, 1.0
        SCALEC  zmm0
        ; silt lies in drifts
        NOISE2  34.0, 30.0, 5.0, 2.0
        mov     eax, 3
        call    f2
        vmulk   zmm0, zmm0, 0.55
        vmovaps zmm1, V(15)
        vma231k zmm0, zmm1, 1.5
        vaddk   zmm0, zmm0, 0.02
        vmovaps zmm1, V(16)
        vma231k zmm0, zmm1, -0.12
        vsat    zmm0
        vmovaps V(17), zmm0
        vmulk   zmm1, zmm19, -0.75
        vaddk   zmm1, zmm1, 1.0
        vmulps  zmm0, zmm0, zmm1
        vmulk   zmm0, zmm0, 1.25
        vmink   zmm0, zmm0, 0.72
        TOCOL   zmm0, 0.255, 0.215, 0.140
        ; a green bloom of algae
        NOISE2  1.3, 1.7, 21.0, 32.0
        mov     eax, 5
        call    f2
        vmulk   zmm0, zmm0, 1.1
        vmovk   zmm1, 1.0
        vsubps  zmm1, zmm1, zmm19
        vsat    zmm0
        vmulps  zmm0, zmm0, zmm1
        TOCOL   zmm0, 0.135, 0.170, 0.085
        ; ---- the years: whole regions bleached, others stained, the drawing half gone
        NOISE2  0.95, 1.25, 51.0, 12.0
        mov     eax, 6
        call    f2
        vmulk   zmm0, zmm0, 1.9
        vaddk   zmm0, zmm0, 0.33
        vsat    zmm0
        vmovaps V(27), zmm0
        vmovk   zmm1, 1.0
        vmulk   zmm2, zmm19, 0.8
        vsubps  zmm1, zmm1, zmm2
        vmulps  zmm0, zmm0, zmm1
        vmulk   zmm0, zmm0, 0.62
        vmovaps V(28), zmm0
        TOCOL   zmm0, 0.330, 0.290, 0.215
        NOISE2  5.3, 4.7, 71.0, 62.0
        mov     eax, 5
        call    f2
        vmulk   zmm0, zmm0, 0.75
        vmovaps zmm1, V(27)
        vma231k zmm0, zmm1, -0.42
        vaddk   zmm0, zmm0, 1.04
        vmaxk   zmm0, zmm0, 0.30
        SCALEC  zmm0
        ; ---- fallen leaves
        mov     r14d, 0
.leaf:  mov     eax, r14d
        call    leaf_parm                               ; xmm0 x, xmm1 y, xmm2 cos, xmm3 sin, xmm4 1/len ; eax hash
        vbroadcastss zmm5, xmm0
        vbroadcastss zmm6, xmm1
        vbroadcastss zmm7, xmm2
        vbroadcastss zmm8, xmm3
        vbroadcastss zmm9, xmm4
        vsubps  zmm5, zmm5, V(0)
        vsubps  zmm6, zmm6, V(1)
        vmulps  zmm10, zmm5, zmm7
        vfmadd231ps zmm10, zmm6, zmm8
        vmulps  zmm10, zmm10, zmm9                      ; along
        vmulps  zmm11, zmm6, zmm7
        vfnmadd231ps zmm11, zmm5, zmm8
        vmulps  zmm11, zmm11, zmm9                      ; across
        vabs    zmm12, zmm10
        vabs    zmm13, zmm11
        vmaxps  zmm12, zmm12, zmm13
        vcmpk   k1, zmm12, lt, 0.75
        kortestw k1, k1
        jz      .nleaf
        mov     r15d, eax
        vmulps  zmm12, zmm10, zmm10                     ; the midrib curls
        vma231k zmm11, zmm12, 0.35
        vmovaps V(23), zmm10
        vmovaps V(24), zmm11
        ; half width w(a), a = along+.5
        vaddk   zmm12, zmm10, 0.5
        vmaxk   zmm12, zmm12, 0.0
        vmovk   zmm13, 1.0
        vsubps  zmm13, zmm13, zmm12
        vmaxk   zmm13, zmm13, 0.0
        vsqrtps zmm14, zmm12
        vmulps  zmm13, zmm13, zmm14                     ; sqrt(a)(1-a)
        vmulk   zmm13, zmm13, 0.62
        vabs    zmm14, zmm11
        vsubps  zmm13, zmm13, zmm14                     ; >0 inside
        vmovaps V(25), zmm13
        ; its shadow
        vmulk   zmm0, zmm13, 9.0
        vaddk   zmm0, zmm0, 0.75
        vsat    zmm0
        vmulk   zmm0, zmm0, -0.55
        vaddk   zmm0, zmm0, 1.0
        SCALEC  zmm0
        vmovaps zmm0, V(12)
        vmulk   zmm0, zmm0, 0.03
        vaddps  zmm0, zmm0, V(25)
        vmulk   zmm0, zmm0, 60.0
        vsat    zmm0
        vmovaps V(26), zmm0
        mov     eax, r15d
        and     eax, 3
        cmp     eax, 1
        jb      .c0
        je      .c1
        TOCOL   zmm0, 0.115, 0.062, 0.030
        jmp     .cd
.c0:    TOCOL   zmm0, 0.330, 0.170, 0.045
        jmp     .cd
.c1:    TOCOL   zmm0, 0.230, 0.070, 0.028
.cd:    ; veins
        vmovaps zmm1, V(24)
        vabs    zmm1, zmm1
        vmovaps zmm0, V(23)
        vmulk   zmm0, zmm0, 62.0
        opk3    vfnmadd231ps, zmm0, zmm1, 48.0
        call    vsin
        vmulps  zmm0, zmm0, zmm0
        vmulps  zmm0, zmm0, zmm0
        vmulk   zmm0, zmm0, 0.30
        vmovaps zmm1, V(24)
        vabs    zmm1, zmm1
        vmulk   zmm1, zmm1, -70.0
        vaddk   zmm1, zmm1, 1.0
        vmaxk   zmm1, zmm1, 0.0
        vaddps  zmm0, zmm0, zmm1
        vma231k zmm0, zmm0, 0.0
        vmovaps zmm1, V(14)
        vma231k zmm0, zmm1, 0.35
        vmulps  zmm0, zmm0, V(26)
        vaddk   zmm0, zmm0, 1.0
        SCALEC  zmm0
        vmovk   zmm1, 1.0
        vsubps  zmm1, zmm1, V(26)
        vmulps  zmm19, zmm19, zmm1
.nleaf: inc     r14d
        cmp     r14d, 13
        jb      .leaf
        ; ---- pack: square roots, 8 bits each, gold on top
%assign i 0
%rep 3
        vmovaps Z(i), V(20+i)
        vsat    Z(i)
        vsqrtps Z(i), Z(i)
        vmulk   Z(i), Z(i), 255.0
        vcvtps2dq Z(i), Z(i)
%assign i i+1
%endrep
        vmulk   zmm3, zmm19, 255.0
        vcvtps2dq zmm3, zmm3
        vpslld  zmm3, zmm3, 24
        vpslld  zmm0, zmm0, 16
        vpslld  zmm1, zmm1, 8
        vpord   zmm0, zmm0, zmm1
        vpord   zmm0, zmm0, zmm2
        vpord   zmm0, zmm0, zmm3
        imul    rax, r12, TW*4
        add     rax, [pTex]
        vmovdqa32 [rax+rbx*4], zmm0
        add     ebx, 16
        cmp     ebx, TW
        jb      .x
        UNFRAME
        ret
        section .rodata
        align 4
k16f:   dd 16.0
k12f:   dd 12.0
k3f:    dd 3.0
k4f:    dd 4.0
kleaf:  ; x, y, angle, 1/length
        dd 0.42,0.36,0.6,11.0,  0.60,0.29,2.4,13.0, 0.35,0.52,4.0,15.0, 2.95,1.55,1.1,10.5, 2.78,1.66,3.5,13.5
        dd 3.05,1.33,5.2,14.0,  1.32,0.24,2.9,12.0, 2.23,0.33,0.3,14.5, 0.22,1.50,5.6,12.0, 1.02,0.66,1.9,16.0
        dd 2.62,1.30,4.4,15.0,  1.92,1.62,0.9,13.0, 1.71,0.52,3.8,17.0
        section .text
leaf_parm:                                              ; eax = i
        mov     ecx, eax
        shl     ecx, 4
        lea     rdx, [kleaf]
        add     rdx, rcx
        vmovss  xmm0, [rdx+8]
        sub     rsp, 8
        call    vsincos
        add     rsp, 8
        vmovaps xmm3, xmm0
        vmovaps xmm2, xmm1
        vmovss  xmm0, [rdx]
        vmovss  xmm1, [rdx+4]
        vmovss  xmm4, [rdx+12]
        imul    eax, eax, 0x9E3779B1
        shr     eax, 13
        ret

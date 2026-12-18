; shade.inc - the camera. Rays meet the moving surface; Fresnel splits them between the sky and the floor.
        section .bss
        alignb 16
eye:    resd 4
fwd:    resd 4
rgt:    resd 4
upv:    resd 4
pxs:    resd 1                                          ; tan(half fov) / (H/2)
        section .rodata
        align 4
ktaps:  dd 0.375,0.125, 0.875,0.375, 0.125,0.625, 0.625,0.875  ; rotated grid
        dd 0.25,0.25,   0.75,0.10,   0.05,0.90,   0.90,0.70
        section .text
; ---- packed 11:11:10 map, bilinear. zmm0,zmm1 = texel coords, rsi = base, edx = height, width 2048 -> zmm0..2 in 0..1 (roots)
fetch3: vpbroadcastd zmm3, edx
        vpaddk  zmm3, zmm3, -2
        vcvtdq2ps zmm3, zmm3
        vmaxk   zmm0, zmm0, 0.0
        vmaxk   zmm1, zmm1, 0.0
        vmink   zmm0, zmm0, 2046.0
        vminps  zmm1, zmm1, zmm3
        vcvttps2dq zmm4, zmm0
        vcvttps2dq zmm5, zmm1
        vcvtdq2ps zmm6, zmm4
        vcvtdq2ps zmm7, zmm5
        vsubps  zmm0, zmm0, zmm6                        ; fx
        vsubps  zmm1, zmm1, zmm7                        ; fy
        vpslld  zmm5, zmm5, 11
        vpaddd  zmm4, zmm4, zmm5
%assign i 0
%rep 4
        kxnorw  k7, k7, k7
        vpgatherdd Z(5+i){k7}, [rsi+zmm4*4+(i&1)*4+(i>>1)*2048*4]
%assign i i+1
%endrep
        vmulps  zmm12, zmm0, zmm1                       ; w11
        vsubps  zmm11, zmm1, zmm12                      ; w01 (y)
        vsubps  zmm10, zmm0, zmm12                      ; w10 (x)
        vmovk   zmm9, 1.0
        vsubps  zmm9, zmm9, zmm0
        vsubps  zmm9, zmm9, zmm11                       ; w00
%assign i 0
%rep 4
        vpsrld  zmm13, Z(5+i), 21
        vpsrld  zmm14, Z(5+i), 10
        vpandk  zmm14, zmm14, 0x7ff
        vpandk  zmm15, Z(5+i), 0x3ff
        vcvtdq2ps zmm13, zmm13
        vcvtdq2ps zmm14, zmm14
        vcvtdq2ps zmm15, zmm15
%if i==0
        vmulps  zmm0, zmm13, zmm9
        vmulps  zmm1, zmm14, zmm9
        vmulps  zmm2, zmm15, zmm9
%else
        vfmadd231ps zmm0, zmm13, Z(9+i)
        vfmadd231ps zmm1, zmm14, Z(9+i)
        vfmadd231ps zmm2, zmm15, Z(9+i)
%endif
%assign i i+1
%endrep
        vmulk   zmm0, zmm0, 4.8851978505e-4
        vmulk   zmm1, zmm1, 4.8851978505e-4
        vmulk   zmm2, zmm2, 9.7751710655e-4
        ret
; ---- floor stone: 8:8:8:8, bilinear, 4096 wide -> zmm0..2 albedo, zmm3 gold
fetch4: vmaxk   zmm0, zmm0, 0.0
        vmaxk   zmm1, zmm1, 0.0
        vmink   zmm0, zmm0, 4094.0
        vmink   zmm1, zmm1, 2302.0
        vcvttps2dq zmm4, zmm0
        vcvttps2dq zmm5, zmm1
        vcvtdq2ps zmm6, zmm4
        vcvtdq2ps zmm7, zmm5
        vsubps  zmm0, zmm0, zmm6
        vsubps  zmm1, zmm1, zmm7
        vpslld  zmm5, zmm5, 12
        vpaddd  zmm4, zmm4, zmm5
        mov     rsi, [pTex]
%assign i 0
%rep 4
        kxnorw  k7, k7, k7
        vpgatherdd Z(5+i){k7}, [rsi+zmm4*4+(i&1)*4+(i>>1)*TW*4]
%assign i i+1
%endrep
        vmulps  zmm12, zmm0, zmm1
        vsubps  zmm11, zmm1, zmm12
        vsubps  zmm10, zmm0, zmm12
        vmovk   zmm9, 1.0
        vsubps  zmm9, zmm9, zmm0
        vsubps  zmm9, zmm9, zmm11
        vpbroadcastd zmm4, [kff]
%assign i 0
%rep 4
        vpsrld  zmm13, Z(5+i), 16
        vpandd  zmm13, zmm13, zmm4
        vpsrld  zmm14, Z(5+i), 8
        vpandd  zmm14, zmm14, zmm4
        vpandd  zmm15, Z(5+i), zmm4
        vpsrld  Z(5+i), Z(5+i), 24
        vcvtdq2ps zmm13, zmm13
        vcvtdq2ps zmm14, zmm14
        vcvtdq2ps zmm15, zmm15
        vcvtdq2ps Z(5+i), Z(5+i)
%if i==0
        vmulps  zmm0, zmm13, zmm9
        vmulps  zmm1, zmm14, zmm9
        vmulps  zmm2, zmm15, zmm9
        vmulps  zmm3, zmm5, zmm9
%else
        vfmadd231ps zmm0, zmm13, Z(9+i)
        vfmadd231ps zmm1, zmm14, Z(9+i)
        vfmadd231ps zmm2, zmm15, Z(9+i)
        vfmadd231ps zmm3, Z(5+i), Z(9+i)
%endif
%assign i i+1
%endrep
        vmulk   zmm0, zmm0, 0.0039215686
        vmulk   zmm1, zmm1, 0.0039215686
        vmulk   zmm2, zmm2, 0.0039215686
        vmulk   zmm3, zmm3, 0.0039215686
        vmulps  zmm0, zmm0, zmm0
        vmulps  zmm1, zmm1, zmm1
        vmulps  zmm2, zmm2, zmm2
        ret
        section .rodata
        align 4
kff:    dd 0xff
kinvs:  dd 3.0518509475997192e-5
        section .text
; the cosine modes make the water beyond a wall the mirror image of the water before it: fold into the pool, note the flips
%macro FOLD 5                                           ; coord, literal 1/(2L), literal 2L, literal L, sign out (tmp zmm15)
        vmulk   zmm15, %1, %2
        vrndscaleps zmm15, zmm15, 0
        opk3    vfnmadd231ps, %1, zmm15, %3             ; -L..L
        vpandk  %5, %1, 0x80000000
        vpandk  %1, %1, 0x7fffffff
%endmacro
; ---- surface slopes at world (zmm0, zmm1), shutter time zmm2 (0..1) -> zmm0 gx, zmm1 gy
fetchs: FOLD    zmm0, 0.15625, 6.4, 3.2, zmm13
        FOLD    zmm1, 0.27777777778, 3.6, 1.8, zmm14
        vbroadcastss zmm3, [sww]
        vmovk   zmm4, 2048.0
        vdivps  zmm3, zmm4, zmm3
        vsubps  zmm0, zmm0, [swx]{1to16}
        vsubps  zmm1, zmm1, [swy]{1to16}
        vmulps  zmm0, zmm0, zmm3
        vmulps  zmm1, zmm1, zmm3
        vsubk   zmm0, zmm0, 0.5
        vsubk   zmm1, zmm1, 0.5
        vmaxk   zmm0, zmm0, 0.0
        vmaxk   zmm1, zmm1, 0.0
        vmink   zmm0, zmm0, 2046.0
        vmink   zmm1, zmm1, 1150.0
        vcvttps2dq zmm4, zmm0
        vcvttps2dq zmm5, zmm1
        vcvtdq2ps zmm6, zmm4
        vcvtdq2ps zmm7, zmm5
        vsubps  zmm0, zmm0, zmm6
        vsubps  zmm1, zmm1, zmm7
        vpslld  zmm5, zmm5, 11
        vpaddd  zmm4, zmm4, zmm5
        vmulps  zmm12, zmm0, zmm1
        vsubps  zmm11, zmm1, zmm12
        vsubps  zmm10, zmm0, zmm12
        vmovk   zmm9, 1.0
        vsubps  zmm3, zmm9, zmm2                        ; time weights: zmm3 open, zmm2 close
        vsubps  zmm9, zmm9, zmm0
        vsubps  zmm9, zmm9, zmm11
        vpxord  zmm0, zmm0, zmm0
        vpxord  zmm1, zmm1, zmm1
%assign f 0
%rep 2
%if f==0
        mov     rsi, [pS0]
%else
        mov     rsi, [pS1]
%endif
        vpxord  zmm7, zmm7, zmm7
        vpxord  zmm8, zmm8, zmm8
%assign i 0
%rep 4
        kxnorw  k7, k7, k7
        vpgatherdd zmm5{k7}, [rsi+zmm4*4+(i&1)*4+(i>>1)*GW*4]
        vpslld  zmm6, zmm5, 16
        vpsrad  zmm6, zmm6, 16
        vpsrad  zmm5, zmm5, 16
        vcvtdq2ps zmm6, zmm6
        vcvtdq2ps zmm5, zmm5
        vfmadd231ps zmm7, zmm6, Z(9+i)
        vfmadd231ps zmm8, zmm5, Z(9+i)
%assign i i+1
%endrep
        vfmadd231ps zmm0, zmm7, Z(3-f)
        vfmadd231ps zmm1, zmm8, Z(3-f)
%assign f f+1
%endrep
        vmulps  zmm0, zmm0, [kinvs]{1to16}
        vmulps  zmm1, zmm1, [kinvs]{1to16}
        vpxord  zmm0, zmm0, zmm13
        vpxord  zmm1, zmm1, zmm14
        ret
; ---- height at (zmm0, zmm1), metres
fetchh: FOLD    zmm0, 0.15625, 6.4, 3.2, zmm13
        FOLD    zmm1, 0.27777777778, 3.6, 1.8, zmm14
        vbroadcastss zmm3, [sww]
        vmovk   zmm4, 2048.0
        vdivps  zmm3, zmm4, zmm3
        vsubps  zmm0, zmm0, [swx]{1to16}
        vsubps  zmm1, zmm1, [swy]{1to16}
        vmulps  zmm0, zmm0, zmm3
        vmulps  zmm1, zmm1, zmm3
        mov     rsi, [pHh]
        mov     ecx, GW
        mov     edx, GH
        jmp     tex2d
; ---- sky in direction (zmm0,1,2), z >= 0. -> zmm0..2. The sun itself is a lobe of width L_glw.
env:    vmaxk   zmm2, zmm2, 0.001
        vmulps  zmm3, zmm0, [glow]{1to16}
        vfmadd231ps zmm3, zmm1, [glow+4]{1to16}
        vfmadd231ps zmm3, zmm2, [glow+8]{1to16}
        vmovaps zmm16, zmm3
        vaddk   zmm2, zmm2, 1.0
        vdivps  zmm0, zmm0, zmm2
        vdivps  zmm1, zmm1, zmm2
        vmulk   zmm0, zmm0, 1024.0
        vmulk   zmm1, zmm1, 1024.0
        vaddk   zmm0, zmm0, 1023.5
        vaddk   zmm1, zmm1, 1023.5
        mov     rsi, [pEnv]
        mov     edx, EN
        call    fetch3
        vmulk   zmm0, zmm0, QSKY
        vmulk   zmm1, zmm1, QSKY
        vmulk   zmm2, zmm2, QSKY
        vmulps  zmm8, zmm0, zmm0
        vmulps  zmm9, zmm1, zmm1
        vmulps  zmm10, zmm2, zmm2
        vsubk   zmm0, zmm16, 1.0
        LANE    zmm1, L_glw
        vmulps  zmm0, zmm0, zmm1                        ; -(1-cos)/w
        vcmpk   k1, zmm0, gt, -14.0
        kortestw k1, k1
        jz      .no
        call    vexp
        LANE    zmm1, L_glint
        vmulps  zmm0, zmm0, zmm1
        LANE    zmm1, L_sunr
        vfmadd231ps zmm8, zmm0, zmm1
        LANE    zmm1, L_sung
        vfmadd231ps zmm9, zmm0, zmm1
        LANE    zmm1, L_sunb
        vfmadd231ps zmm10, zmm0, zmm1
.no:    vmovaps zmm0, zmm8
        vmovaps zmm1, zmm9
        vmovaps zmm2, zmm10
        ret
; ---- the floor at (zmm16, zmm17) seen through zmm18 metres of water -> zmm0..2
floor:  FOLD    zmm16, 0.15625, 6.4, 3.2, zmm13
        FOLD    zmm17, 0.27777777778, 3.6, 1.8, zmm14
        vmovk   zmm3, 2048.0
        vdivps  zmm3, zmm3, [fww]{1to16}
        vsubps  zmm19, zmm16, [fwx]{1to16}
        vsubps  zmm20, zmm17, [fwy]{1to16}
        vmulps  zmm0, zmm19, zmm3
        vmulps  zmm1, zmm20, zmm3
        vsubk   zmm0, zmm0, 0.5
        vsubk   zmm1, zmm1, 0.5
        vaddps  zmm3, zmm3, zmm3
        vmulps  zmm19, zmm19, zmm3
        vmulps  zmm20, zmm20, zmm3
        mov     rsi, [pCau]
        mov     edx, GH
        call    fetch3
        vmulk   zmm0, zmm0, CMAXQ
        vmulk   zmm1, zmm1, CMAXQ
        vmulk   zmm2, zmm2, CMAXQ
        vmulps  zmm21, zmm0, zmm0
        vmulps  zmm22, zmm1, zmm1
        vmulps  zmm23, zmm2, zmm2
        vsubk   zmm0, zmm19, 0.5
        vsubk   zmm1, zmm20, 0.5
        call    fetch4                                  ; albedo, gold
        LANE    zmm4, L_sunr
        vmulps  zmm21, zmm21, zmm4
        LANE    zmm4, L_sung
        vmulps  zmm22, zmm22, zmm4
        LANE    zmm4, L_sunb
        vmulps  zmm23, zmm23, zmm4                      ; sunlight on the floor
        LANE    zmm5, L_ambr
        LANE    zmm6, L_ambg
        LANE    zmm7, L_ambb
        ; stone, plus gold's own shine
        LANE    zmm8, L_shine
        vmulps  zmm8, zmm8, zmm3
        vmulk   zmm9, zmm8, 1.00
        vmulk   zmm10, zmm8, 0.60
        vmulk   zmm11, zmm8, 0.16
        vaddps  zmm9, zmm9, zmm0
        vaddps  zmm10, zmm10, zmm1
        vaddps  zmm11, zmm11, zmm2
        vmulps  zmm24, zmm9, zmm21
        vmulps  zmm25, zmm10, zmm22
        vmulps  zmm26, zmm11, zmm23
        vfmadd231ps zmm24, zmm0, zmm5
        vfmadd231ps zmm25, zmm1, zmm6
        vfmadd231ps zmm26, zmm2, zmm7
        ; water: red goes first; what it takes it gives back as a dim green haze
        LANE    zmm27, L_turb
        vmulps  zmm28, zmm18, zmm27
        vfmadd231ps zmm5, zmm21, [kp15]{1to16}
        vfmadd231ps zmm6, zmm22, [kp15]{1to16}
        vfmadd231ps zmm7, zmm23, [kp15]{1to16}
        vmulk   zmm29, zmm5, 0.030
        vmulk   zmm30, zmm6, 0.050
        vmulk   zmm31, zmm7, 0.062
        vmulk   zmm0, zmm28, -1.0
        call    vexp
        vsubps  zmm24, zmm24, zmm29
        vfmadd213ps zmm24, zmm0, zmm29
        vmulk   zmm0, zmm28, -0.42
        call    vexp
        vsubps  zmm25, zmm25, zmm30
        vfmadd213ps zmm25, zmm0, zmm30
        vmulk   zmm0, zmm28, -0.50
        call    vexp
        vsubps  zmm26, zmm26, zmm31
        vfmadd213ps zmm26, zmm0, zmm31
        vmovaps zmm0, zmm24
        vmovaps zmm1, zmm25
        vmovaps zmm2, zmm26
        ret
        section .rodata
        align 4
kp15:   dd 0.15
kgold:  dd 0.618033988
        section .text
; ================================================================================ one row of the picture
; slots: 0-2 ray d, 3-5 ray o, 6-8 sum, 9 time, 10-11 hit xy, 12-14 n, 15 cosi, 16-18 sky part, 19 F, 20.. scratch, 61 env
%macro SS 2
        vmovaps V(%1), %2
%endmacro
%macro BB 2
        vbroadcastss %1, [%2]
%endmacro
shade_row:
        FRAME   70
        mov     r12, rdi
        LANESS  xmm0, L_spp
        vcvtss2si r14d, xmm0
        xor     ebx, ebx
.x:     vpxord  zmm0, zmm0, zmm0
        SS      6, zmm0
        SS      7, zmm0
        SS      8, zmm0
        SS      38, zmm0
        vmovk   zmm0, 1.0e9
        SS      37, zmm0
        ; per-pixel random start
        BCI     zmm0, ebx
        vpmulk  zmm0, zmm0, 0x27d4eb2f
        imul    eax, r12d, 0x165667b1
        imul    ecx, [frame], 0x9e3779b1
        add     eax, ecx
        vpbroadcastd zmm1, eax
        vpaddd  zmm0, zmm0, zmm1
        call    vhash
        SS      30, zmm0
        call    vu2f
        SS      31, zmm0
        vmovaps zmm0, V(30)
        call    vhashf
        SS      32, zmm0
        xor     r13d, r13d
.s:     mov     eax, r13d
        and     eax, 7
        lea     rcx, [ktaps]
        lea     rcx, [rcx+rax*8]
        BCI     zmm0, ebx
        vcvtdq2ps zmm0, zmm0
        vaddps  zmm0, zmm0, [rcx]{1to16}
        vsubps  zmm0, zmm0, [rt_w2]{1to16}
        vmulps  zmm0, zmm0, [pxs]{1to16}                ; X
        vcvtsi2ss xmm1, xmm1, r12d
        vaddss  xmm1, xmm1, [rcx+4]
        vsubss  xmm1, xmm1, [rt_h2]
        vmulss  xmm1, xmm1, [pxs]
        vbroadcastss zmm1, xmm1
        vneg    zmm1, zmm1                              ; Y up
        ; time within the shutter, place on the lens
        vcvtsi2ss xmm2, xmm2, r13d                      ; three golden-like steps: any prefix is well spread
        vbroadcastss zmm2, xmm2
        vmulk   zmm4, zmm2, 0.8191725134
        vaddps  zmm4, zmm4, V(31)
        vfract  zmm4, zmm4, zmm6
        SS      9, zmm4
        vmulk   zmm5, zmm2, 0.6710436067
        vaddps  zmm5, zmm5, V(32)
        vfract  zmm5, zmm5, zmm6
        vmulk   zmm4, zmm2, 0.5497004779
        vaddps  zmm4, zmm4, V(31)
        vaddps  zmm4, zmm4, V(32)
        vfract  zmm4, zmm4, zmm6
        SS      33, zmm0
        SS      34, zmm1
        vsqrtps zmm4, zmm4
        LANE    zmm6, L_apt
        vmulps  zmm4, zmm4, zmm6
        SS      35, zmm4                                ; lens radius
        vmulk   zmm0, zmm5, 6.2831853
        call    vsincos
        vmulps  zmm2, zmm0, V(35)                       ; lens y
        vmulps  zmm3, zmm1, V(35)                       ; lens x
        vmovaps zmm0, V(33)
        vmovaps zmm1, V(34)
        LANE    zmm7, L_foc
        vdivps  zmm4, zmm3, zmm7
        vdivps  zmm5, zmm2, zmm7
        vsubps  zmm0, zmm0, zmm4                        ; aim at the plane of focus
        vsubps  zmm1, zmm1, zmm5
%assign i 0
%rep 3
        BB      zmm8, fwd+i*4
        vfmadd231ps zmm8, zmm0, [rgt+i*4]{1to16}
        vfmadd231ps zmm8, zmm1, [upv+i*4]{1to16}
        BB      Z(9+i), eye+i*4
        vfmadd231ps Z(9+i), zmm3, [rgt+i*4]{1to16}
        vfmadd231ps Z(9+i), zmm2, [upv+i*4]{1to16}
        SS      i, zmm8
%assign i i+1
%endrep
        SS      3, zmm9
        SS      4, zmm10
        SS      5, zmm11
        vmovaps zmm0, V(0)
        vmovaps zmm1, V(1)
        vmovaps zmm2, V(2)
        call    vnorm3
        SS      0, zmm0
        SS      1, zmm1
        SS      2, zmm2
        LANESS  xmm0, L_under
        vucomiss xmm0, [rt_half]
        ja      .under
        ; ---------------------------------------------------------------- from the air
        vmovaps zmm2, V(2)
        vmink   zmm2, zmm2, -0.004
        SS      2, zmm2
        vmovaps zmm3, V(5)
        vdivps  zmm3, zmm3, zmm2
        vneg    zmm3, zmm3                              ; t
%macro HITXY 0
        vmovaps zmm0, V(3)
        vfmadd231ps zmm0, zmm3, V(0)
        vmovaps zmm1, V(4)
        vfmadd231ps zmm1, zmm3, V(1)
        SS      10, zmm0
        SS      11, zmm1
%endmacro
        HITXY
        LANESS  xmm4, L_relief
        vucomiss xmm4, [rt_half]
        jb      .flat
        mov     r15d, 2
.rel:   call    fetchh
        vsubps  zmm3, zmm0, V(5)
        vdivps  zmm3, zmm3, V(2)
        HITXY
        dec     r15d
        jnz     .rel
.flat:  SS      36, zmm3
        vmovaps zmm2, V(9)
        call    fetchs
        ; far away the camera cannot resolve the smallest slopes
        vmovaps zmm2, V(36)
        vmulps  zmm2, zmm2, zmm2
        vmulps  zmm2, zmm2, zmm2
        vmulk   zmm2, zmm2, 0.035
        vaddk   zmm2, zmm2, 1.0
        vmovk   zmm3, 1.0
        vdivps  zmm2, zmm3, zmm2
        vmulps  zmm0, zmm0, zmm2
        vmulps  zmm1, zmm1, zmm2
        vmulps  zmm2, zmm0, zmm0
        vfmadd231ps zmm2, zmm1, zmm1
        vaddk   zmm2, zmm2, 1.0
        vrsqrt14ps zmm2, zmm2                           ; nz
        vmulps  zmm0, zmm0, zmm2
        vmulps  zmm1, zmm1, zmm2
        vneg    zmm0, zmm0
        vneg    zmm1, zmm1
        SS      12, zmm0
        SS      13, zmm1
        SS      14, zmm2
        ; cosi = -d.n
        vmulps  zmm3, zmm0, V(0)
        vfmadd231ps zmm3, zmm1, V(1)
        vfmadd231ps zmm3, zmm2, V(2)
        vneg    zmm3, zmm3
        vmaxk   zmm3, zmm3, 0.01
        SS      15, zmm3
        ; Fresnel (Schlick)
        vmovk   zmm4, 1.0
        vsubps  zmm4, zmm4, zmm3
        vmulps  zmm5, zmm4, zmm4
        vmulps  zmm5, zmm5, zmm5
        vmulps  zmm5, zmm5, zmm4
        vmulk   zmm5, zmm5, 0.98
        vaddk   zmm5, zmm5, 0.02
        SS      19, zmm5
        ; reflection
        vaddps  zmm4, zmm3, zmm3
        vmovaps zmm5, V(0)
        vfmadd231ps zmm5, zmm4, zmm0
        vmovaps zmm6, V(1)
        vfmadd231ps zmm6, zmm4, zmm1
        vmovaps zmm7, V(2)
        vfmadd231ps zmm7, zmm4, zmm2
        vabs    zmm2, zmm7
        vmovaps zmm0, zmm5
        vmovaps zmm1, zmm6
        call    env
        SS      16, zmm0
        SS      17, zmm1
        SS      18, zmm2
        ; refraction, eta = 1/1.3331
        vmovaps zmm3, V(15)
        vmovk   zmm7, 1.0
        vfnmadd231ps zmm7, zmm3, zmm3
        vmulk   zmm7, zmm7, -0.5627094
        vaddk   zmm7, zmm7, 1.0
        vsqrtps zmm7, zmm7
        vmulk   zmm8, zmm3, 0.7501397
        vsubps  zmm8, zmm8, zmm7
        vmovaps zmm9, [rsp]
        vmulk   zmm9, zmm9, 0.7501397
        vfmadd231ps zmm9, zmm8, V(12)
        vmovaps zmm10, [rsp+64]
        vmulk   zmm10, zmm10, 0.7501397
        vfmadd231ps zmm10, zmm8, V(13)
        vmovaps zmm11, [rsp+128]
        vmulk   zmm11, zmm11, 0.7501397
        vfmadd231ps zmm11, zmm8, V(14)
        vmink   zmm11, zmm11, -0.05
        vmovk   zmm12, -0.25
        vdivps  zmm18, zmm12, zmm11                     ; path in water
        vmovaps zmm16, V(10)
        vfmadd231ps zmm16, zmm9, zmm18
        vmovaps zmm17, V(11)
        vfmadd231ps zmm17, zmm10, zmm18
        vaddk   zmm18, zmm18, 0.25
        call    floor
        vmovaps zmm5, V(19)
        vmovk   zmm4, 1.0
        vsubps  zmm4, zmm4, zmm5
        vmulps  zmm0, zmm0, zmm4
        vmulps  zmm1, zmm1, zmm4
        vmulps  zmm2, zmm2, zmm4
        vfmadd231ps zmm0, zmm5, V(16)
        vfmadd231ps zmm1, zmm5, V(17)
        vfmadd231ps zmm2, zmm5, V(18)
        jmp     .acc
        ; ---------------------------------------------------------------- from the floor of the pool, looking up
.under: vmovaps zmm2, V(2)
        vmaxk   zmm2, zmm2, 0.02
        SS      2, zmm2
        vmovaps zmm3, V(5)
        vdivps  zmm3, zmm3, zmm2
        vneg    zmm3, zmm3                              ; t to z = 0
        HITXY
        mov     r15d, 1
.urel:  call    fetchh
        vsubps  zmm3, zmm0, V(5)
        vdivps  zmm3, zmm3, V(2)
        HITXY
        dec     r15d
        jnz     .urel
        SS      36, zmm3
        vmovaps zmm2, V(9)
        call    fetchs
        vmulps  zmm2, zmm0, zmm0
        vfmadd231ps zmm2, zmm1, zmm1
        vaddk   zmm2, zmm2, 1.0
        vrsqrt14ps zmm2, zmm2
        vmulps  zmm0, zmm0, zmm2
        vmulps  zmm1, zmm1, zmm2
        vneg    zmm0, zmm0
        vneg    zmm1, zmm1
        SS      12, zmm0
        SS      13, zmm1
        SS      14, zmm2
        vmulps  zmm3, zmm0, V(0)
        vfmadd231ps zmm3, zmm1, V(1)
        vfmadd231ps zmm3, zmm2, V(2)                    ; cosi
        vmaxk   zmm3, zmm3, 0.02
        SS      15, zmm3
        vmovk   zmm4, 1.0
        vfnmadd231ps zmm4, zmm3, zmm3
        vmulk   zmm4, zmm4, -1.7771556
        vaddk   zmm4, zmm4, 1.0                         ; cos^2 t
        vcmpk   k4, zmm4, gt, 0.0
        vmaxk   zmm4, zmm4, 0.0
        vsqrtps zmm4, zmm4                              ; cost
        ; exact Fresnel, both polarisations
        vmulk   zmm5, zmm3, 1.3331
        vsubps  zmm6, zmm5, zmm4
        vaddps  zmm7, zmm5, zmm4
        vdivps  zmm6, zmm6, zmm7
        vmulps  zmm6, zmm6, zmm6
        vmulk   zmm7, zmm4, 1.3331
        vsubps  zmm8, zmm7, zmm3
        vaddps  zmm9, zmm7, zmm3
        vdivps  zmm8, zmm8, zmm9
        vfmadd231ps zmm6, zmm8, zmm8
        vmulk   zmm6, zmm6, 0.5
        vmovk   zmm7, 1.0
        vmovaps zmm7{k4}, zmm6
        SS      19, zmm7
        ; out through the window
        vsubps  zmm8, zmm4, zmm5                        ; cost - eta cosi
        vmovaps zmm9, [rsp]
        vmulk   zmm9, zmm9, 1.3331
        vmovaps zmm10, [rsp+64]
        vmulk   zmm10, zmm10, 1.3331
        vmovaps zmm11, [rsp+128]
        vmulk   zmm11, zmm11, 1.3331
        vfmadd231ps zmm9, zmm8, zmm0
        vfmadd231ps zmm10, zmm8, zmm1
        vfmadd231ps zmm11, zmm8, zmm2
        vmovaps zmm0, zmm9
        vmovaps zmm1, zmm10
        vmovaps zmm2, zmm11
        call    env
        SS      16, zmm0
        SS      17, zmm1
        SS      18, zmm2
        ; or back down to the floor
        vmovaps zmm3, V(15)
        vaddps  zmm4, zmm3, zmm3
        vmovaps zmm9, V(0)
        vfnmadd231ps zmm9, zmm4, V(12)
        vmovaps zmm10, V(1)
        vfnmadd231ps zmm10, zmm4, V(13)
        vmovaps zmm11, V(2)
        vfnmadd231ps zmm11, zmm4, V(14)
        vmink   zmm11, zmm11, -0.05
        vmovk   zmm12, -0.25
        vdivps  zmm18, zmm12, zmm11
        vmovaps zmm16, V(10)
        vfmadd231ps zmm16, zmm9, zmm18
        vmovaps zmm17, V(11)
        vfmadd231ps zmm17, zmm10, zmm18
        vaddps  zmm18, zmm18, V(36)
        call    floor
        vmovaps zmm5, V(19)
        vmulps  zmm0, zmm0, zmm5
        vmulps  zmm1, zmm1, zmm5
        vmulps  zmm2, zmm2, zmm5
        vmovk   zmm4, 1.0
        vsubps  zmm4, zmm4, zmm5
        vfmadd231ps zmm0, zmm4, V(16)
        vfmadd231ps zmm1, zmm4, V(17)
        vfmadd231ps zmm2, zmm4, V(18)
.acc:   vmink   zmm0, zmm0, 60.0
        vmink   zmm1, zmm1, 60.0
        vmink   zmm2, zmm2, 60.0
        SS      40, zmm1
        vaddps  zmm0, zmm0, V(6)
        vaddps  zmm1, zmm1, V(7)
        vaddps  zmm2, zmm2, V(8)
        SS      6, zmm0
        SS      7, zmm1
        SS      8, zmm2
        vmovaps zmm3, V(40)
        vminps  zmm4, zmm3, V(37)
        SS      37, zmm4
        vmaxps  zmm5, zmm3, V(38)
        SS      38, zmm5
        inc     r13d
        cmp     r13d, r14d
        jae     .enough
        cmp     r13d, 4
        jne     .s
        vsubps  zmm4, zmm5, zmm4                        ; four agree? then four are enough
        vmulk   zmm5, zmm5, 0.22
        vaddk   zmm5, zmm5, 0.004
        vcmpps  k1, zmm4, zmm5, 14
        kmovw   eax, k1
        popcnt  eax, eax
        cmp     eax, 3                                  ; one or two restless pixels are only grain
        ja      .s
.enough:
        vcvtsi2ss xmm3, xmm3, r13d
        vmovss  xmm4, [rt_one]
        vdivss  xmm4, xmm4, xmm3
        vbroadcastss zmm3, xmm4
        LANE    zmm4, L_fade
        vmulps  zmm3, zmm3, zmm4
        imul    rax, r12, W*4
        lea     rcx, [fbR]
        add     rax, rcx
        vmulps  zmm0, zmm3, V(6)
        vmulps  zmm1, zmm3, V(7)
        vmulps  zmm2, zmm3, V(8)
        vmovaps [rax+rbx*4], zmm0
        vmovaps [rax+rbx*4+PIX*4], zmm1
        vmovaps [rax+rbx*4+PIX*8], zmm2
        add     ebx, 16
        cmp     ebx, W
        jb      .x
        UNFRAME
        ret
; ================================================================================ frame
%macro CROSS 3                                          ; %1 = %2 x %3 (memory, xmm0-3)
        vmovss  xmm0, [%2+4]
        vmulss  xmm0, xmm0, [%3+8]
        vmovss  xmm1, [%2+8]
        vfnmadd231ss xmm0, xmm1, [%3+4]
        vmovss  xmm1, [%2+8]
        vmulss  xmm1, xmm1, [%3]
        vmovss  xmm2, [%2]
        vfnmadd231ss xmm1, xmm2, [%3+8]
        vmovss  xmm2, [%2]
        vmulss  xmm2, xmm2, [%3+4]
        vmovss  xmm3, [%2+4]
        vfnmadd231ss xmm2, xmm3, [%3]
        vmovss  [%1], xmm0
        vmovss  [%1+4], xmm1
        vmovss  [%1+8], xmm2
%endmacro
%macro NORM 1
        vmovss  xmm0, [%1]
        vmovss  xmm1, [%1+4]
        vmovss  xmm2, [%1+8]
        call    vnorm3
        vmovss  [%1], xmm0
        vmovss  [%1+4], xmm1
        vmovss  [%1+8], xmm2
%endmacro
film_draw:
        LCPY    rt_exposure, L_expo
        LCPY    rt_bloom, L_bloom
        LCPY    rt_contrast, L_contr
        LCPY    rt_sat, L_satu
        call    light_frame
        LANESS  xmm0, L_shot
        vcvtss2si eax, xmm0
        cmp     eax, [lastshot]
        je      .same
        mov     [lastshot], eax
        PFOR    tex_row, TH
.same:
%assign i 0
%rep 3
        vmovss  xmm0, [sunv+i*4]
        vxorps  xmm1, xmm1, xmm1
        vsubss  xmm0, xmm1, xmm0
        vmovss  [glow+i*4], xmm0
        LCPY    eye+i*4, L_ex+i
        LANESS  xmm0, L_tx+i
        vsubss  xmm0, xmm0, [eye+i*4]
        vmovss  [fwd+i*4], xmm0
%assign i i+1
%endrep
        PFOR    env_row, EN
        NORM    fwd
        LANESS  xmm0, L_upz
        vmovss  [upv+8], xmm0
        vmovss  xmm1, [rt_one]
        vsubss  xmm1, xmm1, xmm0
        vmovss  [upv+4], xmm1
        mov     dword [upv], 0
        CROSS   rgt, fwd, upv
        NORM    rgt
        CROSS   upv, rgt, fwd
        LANESS  xmm0, L_fov
        vdivss  xmm0, xmm0, [rt_h2]
        vmovss  [pxs], xmm0
        PFOR    shade_row, H
        call    draw_drops
        ret

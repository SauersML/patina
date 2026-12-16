; rt.inc - the whole renderer runtime for "None of Them Knows".
;
; x86-64 Linux, AVX-512 (F/BW/DQ/VL), no libc, no libraries: raw syscalls, our own threads,
; our own math, our own film stock. Every pixel of every film is computed by code in this
; directory; ffmpeg only packs the finished frames into a file.
;
; A film is one .asm file:
;       %include "lib/rt.inc"
;       film_init:   ret        ; once, after the score is mapped and the threads are up
;       film_step:   ret        ; once per frame IN ORDER, also for frames that are not drawn (simulation)
;       film_draw:   ret        ; fill fbR/fbG/fbB (scene-linear light, planar f32, W*H); then rt post-processes
; Build and run through films/make.py. W, H are assembly-time constants (W a multiple of 16).
;
; CALLING CONVENTION
;   Film callbacks and pfor bodies may clobber every register except rsp.
;   rt_* routines: args rdi rsi rdx rcx r8 r9; preserve rbx rbp r12-r15; clobber all zmm/k.
;   Math (v*): args/results zmm0, zmm1..; clobber ONLY zmm0-zmm7 (and k7); keep every GPR and zmm8-zmm31.
;   Noise (n*): args/results zmm0.. ; clobber ONLY zmm0-zmm15 and k7; keep every GPR and zmm16-zmm31.
;
; LITERALS. x86 has no vector immediates, so the *k macros drop the literal into .rodata and use it
; as an embedded broadcast:  vmulk zmm1, zmm0, 0.5
        bits 64
        default rel
%ifndef W
%define W 1920
%endif
%ifndef H
%define H 1080
%endif
%ifndef FPS
%define FPS 30
%endif
%define PIX (W*H)
%define MAXT 16

%macro opk3 4
        [section .rodata align=4]
        align 4
%%c:    dd %4
        __?SECT?__
        %1 %2, %3, [%%c]{1to16}
%endmacro
%macro vaddk 3
        opk3 vaddps, %1, %2, %3
%endmacro
%macro vsubk 3
        opk3 vsubps, %1, %2, %3
%endmacro
%macro vmulk 3
        opk3 vmulps, %1, %2, %3
%endmacro
%macro vdivk 3
        opk3 vdivps, %1, %2, %3
%endmacro
%macro vmaxk 3
        opk3 vmaxps, %1, %2, %3
%endmacro
%macro vmink 3
        opk3 vminps, %1, %2, %3
%endmacro
%macro vma213k 3                        ; %1 = %1*%2 + K      (Horner step)
        opk3 vfmadd213ps, %1, %2, %3
%endmacro
%macro vma231k 3                        ; %1 = %1 + %2*K
        opk3 vfmadd231ps, %1, %2, %3
%endmacro
%macro vma132k 3                        ; %1 = %1*K + %2
        opk3 vfmadd132ps, %1, %2, %3
%endmacro
%macro vpaddk 3                         ; integer literals
        opk3 vpaddd, %1, %2, %3
%endmacro
%macro vpmulk 3
        opk3 vpmulld, %1, %2, %3
%endmacro
%macro vpandk 3
        opk3 vpandd, %1, %2, %3
%endmacro
%macro vpork 3
        opk3 vpord, %1, %2, %3
%endmacro
%macro vpxork 3
        opk3 vpxord, %1, %2, %3
%endmacro
%macro vmovk 2                          ; zmm = float literal in all lanes
        [section .rodata align=4]
        align 4
%%c:    dd %2
        __?SECT?__
        vbroadcastss %1, [%%c]
%endmacro
%macro vcmpk 4                          ; k = (zmm %3 K): vcmpk k1, zmm0, lt, 0.5   (lt le gt ge eq ne)
        [section .rodata align=4]
        align 4
%%c:    dd %4
        __?SECT?__
        vcmp%3 %+ ps %1, %2, [%%c]{1to16}
%endmacro
%macro vabs 2
        vpandk %1, %2, 0x7fffffff
%endmacro
%macro vneg 2
        vpxork %1, %2, 0x80000000
%endmacro
%macro vfloor 2
        vrndscaleps %1, %2, 9
%endmacro
%macro vfract 3                         ; dst, src, tmp
        vrndscaleps %3, %2, 9
        vsubps %1, %2, %3
%endmacro
%macro vsat 1                           ; clamp 0..1
        vmaxk %1, %1, 0.0
        vmink %1, %1, 1.0
%endmacro
%macro vmix 3                           ; %1 = mix(%1, %2, t=%3); %2 clobbered
        vsubps %2, %2, %1
        vfmadd231ps %1, %2, %3
%endmacro
%macro vsmooth 2                        ; x = x*x*(3-2x), tmp   (x already 0..1)
        vmovk %2, 3.0
        vfnmadd231ps %2, %1, [rt_two]{1to16}
        vmulps %2, %2, %1
        vmulps %1, %1, %2
%endmacro
%macro vsstepr 4                        ; x = smoothstep, lo literal, 1/(hi-lo) literal, tmp
        vsubk %1, %1, %2
        vmulk %1, %1, %3
        vsat %1
        vsmooth %1, %4
%endmacro
%macro LANE 2                           ; zmm = score lane n of this frame, broadcast
        push rax
        mov rax, [lane_ptr]
        vbroadcastss %1, [rax + (%2)*4]
        pop rax
%endmacro
%macro LANESS 2                         ; xmm = score lane n (scalar)
        push rax
        mov rax, [lane_ptr]
        vmovss %1, [rax + (%2)*4]
        pop rax
%endmacro
%macro PFOR 2                           ; run %1(rdi=i, rsi=thread) for i in 0..%2 on every core
        lea rdi, [%1]
        mov esi, %2
        call rt_pfor
%endmacro

        section .rodata
        align 64
rt_iota:        dd 0.0,1.0,2.0,3.0,4.0,5.0,6.0,7.0,8.0,9.0,10.0,11.0,12.0,13.0,14.0,15.0
rt_iotai:       dd 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15
rt_even:        dd 0,2,4,6,8,10,12,14,16,18,20,22,24,26,28,30
rt_odd:         dd 1,3,5,7,9,11,13,15,17,19,21,23,25,27,29,31
rt_ilo:         dd 0,16,1,17,2,18,3,19,4,20,5,21,6,22,7,23
rt_ihi:         dd 8,24,9,25,10,26,11,27,12,28,13,29,14,30,15,31
rt_half:        dd 0.5
rt_one:         dd 1.0
rt_two:         dd 2.0

        section .data
        align 64
; ---- knobs a film may set in film_init or per frame -------------------------------------------
rt_exposure:    dd 1.0          ; linear gain before the film stock
rt_bloom:       dd 0.06         ; share of light the lens scatters (0..0.3)
rt_bloom_wide:  dd 0.75         ; how much each wider halo passes down (0.5 tight .. 1 vast)
rt_contrast:    dd 1.18         ; power after the curve (1 = flat AgX)
rt_sat:         dd 1.20         ; saturation after the curve
rt_grain:       dd 1.6          ; film grain, in 8-bit steps (also dithers; never below 1)
rt_vig:         dd 0.18         ; corner darkening
rt_lift:        dd 0.0, 0.0, 0.0 ; added display-referred black tint r g b
rt_nthreads:    dd 2

        section .bss
        alignb 64
fbR:            resd PIX
fbG:            resd PIX
fbB:            resd PIX
rt_out:         resd PIX
frame:          resd 1          ; current frame number
timev:          resd 1          ; seconds, f32
score_nf:       resd 1
score_nch:      resd 1
score_nev:      resd 1
        alignb 8
score_base:     resq 1
lane_ptr:       resq 1          ; this frame's lanes (f32 x nch)
lanes_base:     resq 1          ; frame 0's lanes (frame-major)
events_ptr:     resq 1          ; events: f32 t, dur, pitch, vel ; i32 track ; f32 a, b, c  (32 bytes, by time)
rt_first:       resd 1
rt_last:        resd 1
rt_every:       resd 1
        alignb 64
pf_fn:          resq 1
pf_n:           resd 1
        alignb 64
pf_next:        resd 1
        alignb 64
pf_gen:         resd 1
        alignb 64
pf_left:        resd 1
        alignb 64
rt_h2:          resd 1          ; H/2, W/2 as floats
rt_w2:          resd 1
        alignb 64
rt_tmp:         resd (W+64)*4*MAXT      ; per-thread row scratch
%define RT_TMP_BYTES ((W+64)*4*4)
rt_stacks:      resb 262144*MAXT
; bloom pyramid: 7 levels, W>>1 .. W>>7, three planes each
%assign lv 1
%assign bo 0
%rep 7
%assign lw W>>lv
%assign lh H>>lv
%assign ls ((lw+15)&~15)
        %assign BLW%[lv] lw
        %assign BLH%[lv] lh
        %assign BLS%[lv] ls
        %assign BLO%[lv] bo
        %assign bo bo+ls*lh
%assign lv lv+1
%endrep
%define BLTOT bo
        alignb 64
bloomA:         resd BLTOT*3
bloomB:         resd BLTOT*3

        section .rodata
        align 8
bl_tab:                                  ; w, h, stride, offset (floats) for levels 1..7
%assign lv 1
%rep 7
        dd BLW%[lv], BLH%[lv], BLS%[lv], BLO%[lv]
%assign lv lv+1
%endrep

        section .text
; ================================================================================ math
; sin(zmm0)
vsin:   vmulk   zmm1, zmm0, 0.318309886183790
        vrndscaleps zmm1, zmm1, 0
        vcvtps2dq zmm2, zmm1
        vpslld  zmm2, zmm2, 31
        opk3    vfnmadd231ps, zmm0, zmm1, 3.140625
        opk3    vfnmadd231ps, zmm0, zmm1, 9.67653589793e-4
        vmulps  zmm3, zmm0, zmm0
        vmovk   zmm4, -2.50521083854e-8
        vma213k zmm4, zmm3, 2.75573192240e-6
        vma213k zmm4, zmm3, -1.98412698413e-4
        vma213k zmm4, zmm3, 8.33333333333e-3
        vma213k zmm4, zmm3, -1.66666666667e-1
        vmulps  zmm3, zmm3, zmm0
        vfmadd231ps zmm0, zmm3, zmm4
        vpxord  zmm0, zmm0, zmm2
        ret
vcos:   vaddk   zmm0, zmm0, 1.57079632679
        jmp     vsin
; zmm0 -> zmm0 = sin, zmm1 = cos
vsincos:
        vmovaps zmm5, zmm0
        call    vsin
        vmovaps zmm6, zmm0
        vaddk   zmm0, zmm5, 1.57079632679
        call    vsin
        vmovaps zmm1, zmm0
        vmovaps zmm0, zmm6
        ret
; e^zmm0, 2^zmm0
vexp:   vmulk   zmm0, zmm0, 1.44269504089
vexp2:  vmaxk   zmm0, zmm0, -126.0
        vmink   zmm0, zmm0, 127.0
        vrndscaleps zmm1, zmm0, 0
        vsubps  zmm0, zmm0, zmm1
        vmovk   zmm2, 1.54035303934e-4
        vma213k zmm2, zmm0, 1.33335581464e-3
        vma213k zmm2, zmm0, 9.61812910763e-3
        vma213k zmm2, zmm0, 5.55041086648e-2
        vma213k zmm2, zmm0, 2.40226506959e-1
        vma213k zmm2, zmm0, 6.93147180560e-1
        vma213k zmm2, zmm0, 1.0
        vscalefps zmm0, zmm2, zmm1
        ret
; log2(zmm0) (x <= 0 is treated as 1e-30), ln(zmm0)
vlog2:  vmaxk   zmm0, zmm0, 1.0e-30
        vgetexpps zmm1, zmm0
        vgetmantps zmm0, zmm0, 0
        vcmpk   k7, zmm0, gt, 1.41421356
        opk3    vmulps, zmm0{k7}, zmm0, 0.5
        opk3    vaddps, zmm1{k7}, zmm1, 1.0
        vsubk   zmm2, zmm0, 1.0
        vaddk   zmm3, zmm0, 1.0
        vdivps  zmm2, zmm2, zmm3
        vmulps  zmm3, zmm2, zmm2
        vmovk   zmm4, 0.412198583
        vma213k zmm4, zmm3, 0.577078016
        vma213k zmm4, zmm3, 0.961796694
        vma213k zmm4, zmm3, 2.88539008
        vfmadd213ps zmm4, zmm2, zmm1
        vmovaps zmm0, zmm4
        ret
vln:    call    vlog2
        vmulk   zmm0, zmm0, 0.693147180560
        ret
; zmm0 ^ zmm1 (x > 0)
vpow:   vmovaps zmm6, zmm1
        call    vlog2
        vmulps  zmm0, zmm0, zmm6
        jmp     vexp2
; atan2(y = zmm0, x = zmm1), error about 1e-5
vatan2: vabs    zmm2, zmm0
        vabs    zmm3, zmm1
        vminps  zmm4, zmm2, zmm3
        vmaxps  zmm5, zmm2, zmm3
        vmaxk   zmm5, zmm5, 1.0e-30
        vdivps  zmm4, zmm4, zmm5
        vmulps  zmm5, zmm4, zmm4
        vmovk   zmm6, -0.01172120
        vma213k zmm6, zmm5, 0.05265332
        vma213k zmm6, zmm5, -0.11643287
        vma213k zmm6, zmm5, 0.19354346
        vma213k zmm6, zmm5, -0.33262347
        vma213k zmm6, zmm5, 0.99997726
        vmulps  zmm6, zmm6, zmm4
        vcmpps  k7, zmm2, zmm3, 14              ; |y| > |x|
        vmovk   zmm5, 1.57079632679
        vsubps  zmm6{k7}, zmm5, zmm6
        vpmovd2m k7, zmm1                       ; x < 0
        vmovk   zmm5, 3.14159265359
        vsubps  zmm6{k7}, zmm5, zmm6
        vpandk  zmm0, zmm0, 0x80000000
        vpord   zmm0, zmm6, zmm0
        ret
; integer hash (zmm0 u32 -> zmm0 u32), and to a float in [0,1)
vhash:  vpsrld  zmm1, zmm0, 16
        vpxord  zmm0, zmm0, zmm1
        vpmulk  zmm0, zmm0, 0x7feb352d
        vpsrld  zmm1, zmm0, 15
        vpxord  zmm0, zmm0, zmm1
        vpmulk  zmm0, zmm0, 0x846ca68b
        vpsrld  zmm1, zmm0, 16
        vpxord  zmm0, zmm0, zmm1
        ret
vhashf: call    vhash
vu2f:   vpsrld  zmm0, zmm0, 9
        vpork   zmm0, zmm0, 0x3f800000
        vsubk   zmm0, zmm0, 1.0
        ret
; normalise (zmm0,zmm1,zmm2)
vnorm3: vmulps  zmm3, zmm0, zmm0
        vfmadd231ps zmm3, zmm1, zmm1
        vfmadd231ps zmm3, zmm2, zmm2
        vmaxk   zmm3, zmm3, 1.0e-30
        vrsqrt14ps zmm4, zmm3
        vmulps  zmm3, zmm3, zmm4
        vmulk   zmm5, zmm4, -0.5
        vfmadd213ps zmm3, zmm4, [rt_m3]{1to16}
        vmulps  zmm4, zmm3, zmm5
        vmulps  zmm0, zmm0, zmm4
        vmulps  zmm1, zmm1, zmm4
        vmulps  zmm2, zmm2, zmm4
        ret
        [section .rodata]
rt_m3:  dd -3.0
        __?SECT?__
; ================================================================================ noise
; Gradient noise, about -0.8..0.8, zero mean, quintic fade (C2).
%macro FADE 3                           ; %1 = fade(%2), %3 tmp
        vmulk   %3, %2, 6.0
        vsubk   %3, %3, 15.0
        vma213k %3, %2, 10.0
        vmulps  %1, %2, %2
        vmulps  %1, %1, %2
        vmulps  %1, %1, %3
%endmacro
%macro G2 4                             ; out, ix, iy (int), fx/fy given as %4 pair in zmm5/6 by caller
        vpmulk  zmm0, %2, 0x27d4eb2f
        vpmulk  zmm1, %3, 0x165667b1
        vpaddd  zmm0, zmm0, zmm1
        call    vhash
        vpandk  zmm1, zmm0, 0xffff
        vpsrld  zmm0, zmm0, 16
        vcvtdq2ps zmm1, zmm1
        vcvtdq2ps zmm0, zmm0
        vmulk   zmm1, zmm1, 3.0517578125e-5
        vmulk   zmm0, zmm0, 3.0517578125e-5
        vsubk   zmm1, zmm1, 1.0
        vsubk   zmm0, zmm0, 1.0
        vmulps  zmm1, zmm1, zmm5
        vfmadd231ps zmm1, zmm0, zmm6
        vmovaps %1, zmm1
%endmacro
; n2(x, y) -> zmm0
n2:     vfloor  zmm2, zmm0
        vfloor  zmm3, zmm1
        vsubps  zmm8, zmm0, zmm2                ; fx
        vsubps  zmm9, zmm1, zmm3                ; fy
        vcvtps2dq zmm10, zmm2
        vcvtps2dq zmm11, zmm3
        vmovaps zmm5, zmm8
        vmovaps zmm6, zmm9
        G2      zmm12, zmm10, zmm11, 0
        vpaddk  zmm7, zmm10, 1
        vsubk   zmm5, zmm8, 1.0
        G2      zmm13, zmm7, zmm11, 0
        vpaddk  zmm11, zmm11, 1
        vsubk   zmm6, zmm9, 1.0
        G2      zmm15, zmm7, zmm11, 0
        vmovaps zmm5, zmm8
        G2      zmm14, zmm10, zmm11, 0
        FADE    zmm0, zmm8, zmm2
        FADE    zmm1, zmm9, zmm2
        vmix    zmm12, zmm13, zmm0
        vmix    zmm14, zmm15, zmm0
        vmix    zmm12, zmm14, zmm1
        vmovaps zmm0, zmm12
        ret
; 3D lattice corner: ints zmm9 (ix) zmm10 (iy) zmm11 (iz) + literal offsets, offsets from corner in zmm5,6,7
%macro G3 4                             ; out, dx, dy, dz (0/1)
        vpaddk  zmm0, zmm9, %2
        vpmulk  zmm0, zmm0, 0x27d4eb2f
        vpaddk  zmm1, zmm10, %3
        vpmulk  zmm1, zmm1, 0x165667b1
        vpaddd  zmm0, zmm0, zmm1
        vpaddk  zmm1, zmm11, %4
        vpmulk  zmm1, zmm1, 0x9e3779b1
        vpaddd  zmm0, zmm0, zmm1
        call    vhash
        vpandk  zmm1, zmm0, 0x3ff
        vcvtdq2ps zmm1, zmm1
        vma132k zmm1, zmm8, 0.001953125         ; zmm8 = -1
        vsubk   zmm2, zmm12, %2 %+ .0
        vmulps  zmm3, zmm1, zmm2
        vpsrld  zmm1, zmm0, 10
        vpandk  zmm1, zmm1, 0x3ff
        vcvtdq2ps zmm1, zmm1
        vma132k zmm1, zmm8, 0.001953125
        vsubk   zmm2, zmm13, %3 %+ .0
        vfmadd231ps zmm3, zmm1, zmm2
        vpsrld  zmm1, zmm0, 20
        vpandk  zmm1, zmm1, 0x3ff
        vcvtdq2ps zmm1, zmm1
        vma132k zmm1, zmm8, 0.001953125
        vsubk   zmm2, zmm14, %4 %+ .0
        vfmadd231ps zmm3, zmm1, zmm2
        vmovaps %1, zmm3
%endmacro
; n3(x, y, z) -> zmm0
n3:     vfloor  zmm3, zmm0
        vsubps  zmm12, zmm0, zmm3
        vcvtps2dq zmm9, zmm3
        vfloor  zmm3, zmm1
        vsubps  zmm13, zmm1, zmm3
        vcvtps2dq zmm10, zmm3
        vfloor  zmm3, zmm2
        vsubps  zmm14, zmm2, zmm3
        vcvtps2dq zmm11, zmm3
        vmovk   zmm8, -1.0
        G3      zmm4, 0,0,0
        G3      zmm5, 1,0,0
        FADE    zmm15, zmm12, zmm2
        vmix    zmm4, zmm5, zmm15
        G3      zmm5, 0,1,0
        G3      zmm6, 1,1,0
        vmix    zmm5, zmm6, zmm15
        FADE    zmm7, zmm13, zmm2
        vmix    zmm4, zmm5, zmm7
        G3      zmm5, 0,0,1
        G3      zmm6, 1,0,1
        vmix    zmm5, zmm6, zmm15
        sub     rsp, 64
        vmovups [rsp], zmm4
        G3      zmm6, 0,1,1
        G3      zmm4, 1,1,1
        vmix    zmm6, zmm4, zmm15
        vmix    zmm5, zmm6, zmm7
        vmovups zmm4, [rsp]
        add     rsp, 64
        FADE    zmm7, zmm14, zmm2
        vmix    zmm4, zmm5, zmm7
        vmovaps zmm0, zmm4
        ret
; fractal sums: eax = octaves (clobbered). f2(x,y)  f3(x,y,z). zmm0 result. Same clobbers as n*, plus stack.
f2:     sub     rsp, 256
        vmovups [rsp], zmm0
        vmovups [rsp+64], zmm1
        vpxord  zmm2, zmm2, zmm2
        vmovups [rsp+128], zmm2
        vmovk   zmm2, 0.5
        vmovups [rsp+192], zmm2
.o:     vmovups zmm0, [rsp]
        vmovups zmm1, [rsp+64]
        call    n2
        vmovups zmm2, [rsp+192]
        vmovups zmm3, [rsp+128]
        vfmadd231ps zmm3, zmm0, zmm2
        vmovups [rsp+128], zmm3
        vmulk   zmm2, zmm2, 0.5
        vmovups [rsp+192], zmm2
        vmovups zmm0, [rsp]                     ; rotate + scale by 2.03 so octaves never line up
        vmovups zmm1, [rsp+64]
        vmulk   zmm2, zmm0, 1.624
        vma231k zmm2, zmm1, 1.218
        vmulk   zmm3, zmm1, 1.624
        vma231k zmm3, zmm0, -1.218
        vaddk   zmm2, zmm2, 17.31
        vaddk   zmm3, zmm3, -9.17
        vmovups [rsp], zmm2
        vmovups [rsp+64], zmm3
        dec     eax
        jnz     .o
        vmovups zmm0, [rsp+128]
        add     rsp, 256
        ret
f3:     sub     rsp, 320
        vmovups [rsp], zmm0
        vmovups [rsp+64], zmm1
        vmovups [rsp+256], zmm2
        vpxord  zmm2, zmm2, zmm2
        vmovups [rsp+128], zmm2
        vmovk   zmm2, 0.5
        vmovups [rsp+192], zmm2
.o:     vmovups zmm0, [rsp]
        vmovups zmm1, [rsp+64]
        vmovups zmm2, [rsp+256]
        call    n3
        vmovups zmm2, [rsp+192]
        vmovups zmm3, [rsp+128]
        vfmadd231ps zmm3, zmm0, zmm2
        vmovups [rsp+128], zmm3
        vmulk   zmm2, zmm2, 0.5
        vmovups [rsp+192], zmm2
        vmovups zmm0, [rsp]
        vmovups zmm1, [rsp+64]
        vmovups zmm4, [rsp+256]
        vmulk   zmm2, zmm0, 1.624
        vma231k zmm2, zmm1, 1.218
        vmulk   zmm3, zmm1, 1.624
        vma231k zmm3, zmm0, -1.218
        vmulk   zmm4, zmm4, 2.03
        vaddk   zmm2, zmm2, 17.31
        vaddk   zmm3, zmm3, -9.17
        vaddk   zmm4, zmm4, 5.77
        vmovups [rsp], zmm2
        vmovups [rsp+64], zmm3
        vmovups [rsp+256], zmm4
        dec     eax
        jnz     .o
        vmovups zmm0, [rsp+128]
        add     rsp, 320
        ret
; ================================================================================ sampling
; Bilinear read of an f32 grid. zmm0 = x, zmm1 = y in texels (texel centres at integers), clamped to the edge.
; rsi = grid, ecx = width, edx = height (stride = width). -> zmm0. Clobbers zmm0-zmm7, k7; keeps GPRs.
tex2d:  vpbroadcastd zmm6, ecx
        vpbroadcastd zmm7, edx
        vpaddk  zmm4, zmm6, -1
        vpaddk  zmm5, zmm7, -1
        vcvtdq2ps zmm4, zmm4
        vcvtdq2ps zmm5, zmm5
        vmaxk   zmm0, zmm0, 0.0
        vmaxk   zmm1, zmm1, 0.0
        vsubk   zmm4, zmm4, 0.001
        vsubk   zmm5, zmm5, 0.001
        vminps  zmm0, zmm0, zmm4
        vminps  zmm1, zmm1, zmm5
        vcvttps2dq zmm2, zmm0
        vcvttps2dq zmm3, zmm1
        vcvtdq2ps zmm4, zmm2
        vcvtdq2ps zmm5, zmm3
        vsubps  zmm0, zmm0, zmm4                ; fx
        vsubps  zmm1, zmm1, zmm5                ; fy
        vpmulld zmm3, zmm3, zmm6
        vpaddd  zmm2, zmm2, zmm3                ; index
        kxnorw  k7, k7, k7
        vgatherdps zmm3{k7}, [rsi+zmm2*4]
        kxnorw  k7, k7, k7
        vgatherdps zmm4{k7}, [rsi+zmm2*4+4]
        vmix    zmm3, zmm4, zmm0
        vpaddd  zmm2, zmm2, zmm6
        kxnorw  k7, k7, k7
        vgatherdps zmm4{k7}, [rsi+zmm2*4]
        kxnorw  k7, k7, k7
        vgatherdps zmm5{k7}, [rsi+zmm2*4+4]
        vmix    zmm4, zmm5, zmm0
        vmix    zmm3, zmm4, zmm1
        vmovaps zmm0, zmm3
        ret
; ================================================================================ threads
; rt_pfor(rdi = fn, esi = n): fn(rdi = i, rsi = thread id) for every i, dynamic scheduling.
rt_pfor:
        push    rbx
        push    rbp
        push    r12
        push    r13
        push    r14
        push    r15
        mov     [pf_fn], rdi
        mov     [pf_n], esi
        mov     dword [pf_next], 0
        mov     eax, [rt_nthreads]
        dec     eax
        mov     [pf_left], eax
        jz      .solo
        lock inc dword [pf_gen]
        mov     eax, 202                        ; futex(&pf_gen, WAKE_PRIVATE, all)
        lea     rdi, [pf_gen]
        mov     esi, 129
        mov     edx, 0x7fffffff
        syscall
.solo:  xor     esi, esi
        call    pf_work
.wait:  mov     edx, [pf_left]
        test    edx, edx
        jz      .done
        mov     eax, 202                        ; futex(&pf_left, WAIT_PRIVATE, seen)
        lea     rdi, [pf_left]
        mov     esi, 128
        xor     r10d, r10d
        syscall
        jmp     .wait
.done:  pop     r15
        pop     r14
        pop     r13
        pop     r12
        pop     rbp
        pop     rbx
        ret
pf_work:                                        ; esi = thread id
        push    rsi
        sub     rsp, 8                          ; rsp is 16-aligned inside fn's caller frame
.l:     mov     edi, 1
        lock xadd [pf_next], edi
        cmp     edi, [pf_n]
        jae     .e
        mov     rsi, [rsp+8]
        call    [pf_fn]
        jmp     .l
.e:     add     rsp, 8
        pop     rsi
        ret
pf_thread:                                      ; r12d = thread id, never returns
        ldmxcsr [rt_csr]
        xor     r13d, r13d                      ; last generation seen
.idle:  mov     eax, [pf_gen]
        cmp     eax, r13d
        jne     .go
        mov     edx, eax
        mov     eax, 202
        lea     rdi, [pf_gen]
        mov     esi, 128
        xor     r10d, r10d
        syscall
        jmp     .idle
.go:    mov     r13d, eax
        push    r12
        push    r13
        mov     esi, r12d
        call    pf_work
        pop     r13
        pop     r12
        lock dec dword [pf_left]
        jnz     .idle
        mov     eax, 202
        lea     rdi, [pf_left]
        mov     esi, 129
        mov     edx, 1
        syscall
        jmp     .idle
        [section .rodata]
        align 4
rt_csr: dd 0x9fc0                               ; round to nearest, denormals are zero
        __?SECT?__
rt_spawn:                                       ; start rt_nthreads-1 workers
        push    r12
        mov     r12d, 1
.l:     cmp     r12d, [rt_nthreads]
        jae     .e
        mov     eax, r12d
        inc     eax
        imul    rax, rax, 262144
        lea     rsi, [rt_stacks]
        add     rsi, rax
        and     rsi, -64
        mov     edi, 0x10f00                    ; VM|FS|FILES|SIGHAND|THREAD
        xor     edx, edx
        xor     r10d, r10d
        xor     r8d, r8d
        mov     eax, 56
        syscall
        test    eax, eax
        jz      pf_thread
        inc     r12d
        jmp     .l
.e:     pop     r12
        ret
; rt_alloc(rdi = bytes) -> rax: zeroed pages, huge pages asked for
rt_alloc:
        push    rbx
        mov     rbx, rdi
        mov     rsi, rdi
        xor     edi, edi
        mov     edx, 3
        mov     r10d, 0x22
        mov     r8, -1
        xor     r9d, r9d
        mov     eax, 9
        syscall
        cmp     rax, -4096
        ja      rt_die
        push    rax
        mov     rdi, rax
        mov     rsi, rbx
        mov     edx, 14
        mov     eax, 28
        syscall
        pop     rax
        pop     rbx
        ret
; rt_load(rdi = path) -> rax = pointer (private, writable), rdx = size
rt_load:
        push    rbx
        push    r12
        sub     rsp, 152
        xor     esi, esi
        xor     edx, edx
        mov     eax, 2
        syscall
        test    eax, eax
        js      rt_die
        mov     ebx, eax
        mov     edi, eax
        mov     rsi, rsp
        mov     eax, 5
        syscall
        mov     r12, [rsp+48]
        xor     edi, edi
        mov     rsi, r12
        mov     edx, 3
        mov     r10d, 2                         ; MAP_PRIVATE
        mov     r8d, ebx
        xor     r9d, r9d
        mov     eax, 9
        syscall
        cmp     rax, -4096
        ja      rt_die
        mov     rdx, r12
        add     rsp, 152
        pop     r12
        pop     rbx
        ret
rt_die: mov     eax, 1
        mov     edi, 2
        lea     rsi, [rt_msg]
        mov     edx, rt_msgl
        syscall
        mov     edi, 1
        mov     eax, 231
        syscall
        [section .rodata]
rt_msg: db "film: cannot open or map an input (args: score.bin first last every)", 10
rt_msgl equ $-rt_msg
        __?SECT?__
; ================================================================================ lens and film stock
; bloom: a pyramid of halves, each blurred, summed back up from the widest.
%macro BLPTR 3                          ; reg = base %2 + (offset of level r8 entry + plane) ; uses r9 = &bl_tab[level]
        mov     eax, [r9+12]
        lea     rax, [rax+r10]
        lea     %1, [%2]
        lea     %1, [%1+rax*4]
%endmacro
bl_down:                                        ; rdi = plane: build and blur levels 1..7 of that plane
        push    r12
        push    r13
        push    r14
        push    r15
        push    rbx
        push    rbp
        mov     r15, rsi                        ; thread
        imul    r10, rdi, BLTOT                 ; plane offset
        imul    rax, rdi, PIX*4
        lea     r14, [fbR]
        add     r14, rax                        ; source
        mov     r13d, W                         ; source stride
        lea     r9, [bl_tab]
        mov     r12d, 7
.lev:   BLPTR   r11, bloomA, 0
        ; ---- halve r14 -> r11
        xor     ebx, ebx
.dy:    mov     eax, ebx
        add     eax, eax
        imul    rax, r13
        lea     rsi, [r14+rax*4]
        lea     rdx, [rsi+r13*4]
        mov     eax, [r9+8]
        imul    rax, rbx
        lea     rdi, [r11+rax*4]
        mov     ecx, [r9+8]
        vmovaps zmm30, [rt_even]
        vmovaps zmm31, [rt_odd]
.dx:    vmovups zmm0, [rsi]
        vmovups zmm1, [rsi+64]
        vaddps  zmm0, zmm0, [rdx]
        vaddps  zmm1, zmm1, [rdx+64]
        vmovaps zmm2, zmm0
        vpermt2ps zmm0, zmm30, zmm1
        vpermt2ps zmm2, zmm31, zmm1
        vaddps  zmm0, zmm0, zmm2
        vmulk   zmm0, zmm0, 0.25
        vmink   zmm0, zmm0, 400.0
        vmovups [rdi], zmm0
        add     rsi, 128
        add     rdx, 128
        add     rdi, 64
        sub     ecx, 16
        jg      .dx
        inc     ebx
        cmp     ebx, [r9+4]
        jb      .dy
        ; ---- blur: rows of A (vertical 1 4 6 4 1) into scratch, horizontal into B
        BLPTR   rbp, bloomB, 0
        mov     rax, r15
        imul    rax, rax, RT_TMP_BYTES
        lea     r8, [rt_tmp+64]
        add     r8, rax                         ; scratch row with 16 floats of margin
        xor     ebx, ebx
.by:    mov     edi, [r9+4]
        dec     edi                             ; h-1
%macro BROW 2                           ; %1 = row pointer for ebx + %2 clamped
        lea     eax, [ebx+%2]
        xor     ecx, ecx
        test    eax, eax
        cmovs   eax, ecx
        cmp     eax, edi
        cmovg   eax, edi
        mov     ecx, [r9+8]
        imul    rax, rcx
        lea     %1, [r11+rax*4]
%endmacro
        BROW    rsi, -2
        push    rsi
        BROW    rsi, -1
        push    rsi
        BROW    rsi, 0
        push    rsi
        BROW    rsi, 1
        push    rsi
        BROW    rsi, 2
        pop     rdx                             ; +1
        pop     rdi                             ; 0
        pop     rax                             ; -1
        pop     rcx                             ; -2
        push    r12
        mov     r12d, [r9+8]
        shl     r12, 2
.vx:    sub     r12, 64
        vmovups zmm0, [rcx+r12]
        vaddps  zmm0, zmm0, [rsi+r12]
        vmovups zmm1, [rax+r12]
        vaddps  zmm1, zmm1, [rdx+r12]
        vfmadd231ps zmm0, zmm1, [bl_4]{1to16}
        vmovups zmm1, [rdi+r12]
        vfmadd231ps zmm0, zmm1, [bl_6]{1to16}
        vmulk   zmm0, zmm0, 0.0625
        vmovups [r8+r12], zmm0
        jnz     .vx
        pop     r12
        vbroadcastss zmm0, [r8]                 ; margins
        vmovups [r8-64], zmm0
        mov     eax, [r9]
        vbroadcastss zmm0, [r8+rax*4-4]
        vmovups [r8+rax*4], zmm0
        mov     eax, [r9+8]
        imul    rax, rbx
        lea     rdi, [rbp+rax*4]
        mov     ecx, [r9+8]
        shl     rcx, 2
.hx:    sub     rcx, 64
        vmovups zmm0, [r8+rcx-8]
        vaddps  zmm0, zmm0, [r8+rcx+8]
        vmovups zmm1, [r8+rcx-4]
        vaddps  zmm1, zmm1, [r8+rcx+4]
        vfmadd231ps zmm0, zmm1, [bl_4]{1to16}
        vmovups zmm1, [r8+rcx]
        vfmadd231ps zmm0, zmm1, [bl_6]{1to16}
        vmulk   zmm0, zmm0, 0.0625
        vmovups [rdi+rcx], zmm0
        jnz     .hx
        inc     ebx
        cmp     ebx, [r9+4]
        jb      .by
        mov     r14, rbp                        ; next level reads the blurred one
        mov     r13d, [r9+8]
        add     r9, 16
        dec     r12d
        jnz     .lev
        ; ---- back up: B[k] += wide * upsample(B[k+1])
        lea     r9, [bl_tab+16*5]
.ulev:  BLPTR   rbp, bloomB, 0                  ; fine
        mov     eax, [r9+16+12]
        add     rax, r10
        lea     r11, [bloomB]
        lea     r11, [r11+rax*4]                ; coarse
        xor     ebx, ebx
.uy:    mov     edi, ebx
        mov     eax, [r9+8]
        imul    rax, rbx
        lea     rsi, [rbp+rax*4]                ; dst row
        vbroadcastss zmm20, [rt_bloom_wide]
        vmovaps zmm21, zmm20
        mov     r12d, [r9]                      ; dst w
        lea     rdx, [r9+16]                    ; coarse table entry
        call    bl_uprow
        inc     ebx
        cmp     ebx, [r9+4]
        jb      .uy
        sub     r9, 16
        lea     rax, [bl_tab]
        cmp     r9, rax
        jae     .ulev
        pop     rbp
        pop     rbx
        pop     r15
        pop     r14
        pop     r13
        pop     r12
        ret
        [section .rodata]
bl_4:   dd 4.0
bl_6:   dd 6.0
        __?SECT?__
; dst row rsi (y = edi, width r12d, rounded up to 16) = zmm21-weighted add: dst = dst*1 + zmm20*up(coarse r11, table rdx)
; r8 = scratch. clobbers rax rcx rdi r13 r14 zmm0-9
bl_uprow:
        mov     eax, edi
        shr     eax, 1                          ; coarse row
        mov     ecx, [rdx+4]
        dec     ecx
        cmp     eax, ecx
        cmova   eax, ecx
        lea     r13d, [eax-1]                   ; neighbour: even rows lean up, odd rows lean down
        test    edi, 1
        jz      .n
        lea     r13d, [eax+1]
.n:     xor     r14d, r14d
        test    r13d, r13d
        cmovs   r13d, r14d
        cmp     r13d, ecx
        cmovg   r13d, ecx
        mov     r14d, [rdx+8]
        imul    rax, r14
        lea     rax, [r11+rax*4]
        imul    r13, r14
        lea     r13, [r11+r13*4]
        shl     r14, 2
.v:     sub     r14, 64
        vmovups zmm0, [rax+r14]
        vmovups zmm1, [r13+r14]
        vmulk   zmm0, zmm0, 0.75
        vma231k zmm0, zmm1, 0.25
        vmovups [r8+r14], zmm0
        jnz     .v
        vbroadcastss zmm0, [r8]
        vmovups [r8-64], zmm0
        mov     eax, [rdx]
        vbroadcastss zmm0, [r8+rax*4-4]
        vmovups [r8+rax*4], zmm0
        vmovaps zmm8, [rt_ilo]
        vmovaps zmm9, [rt_ihi]
        mov     rax, r8
        mov     rdi, rsi
        mov     ecx, r12d
.h:     vmovups zmm0, [rax]
        vmulk   zmm2, zmm0, 0.75
        vmovaps zmm3, zmm2
        vmovups zmm1, [rax-4]
        vma231k zmm2, zmm1, 0.25                ; even pixels
        vmovups zmm1, [rax+4]
        vma231k zmm3, zmm1, 0.25                ; odd pixels
        vmovaps zmm4, zmm2
        vpermt2ps zmm2, zmm8, zmm3
        vpermt2ps zmm4, zmm9, zmm3
        vmovups zmm5, [rdi]
        vfmadd231ps zmm5, zmm2, zmm20
        vmovups [rdi], zmm5
        cmp     ecx, 16
        jle     .e
        vmovups zmm5, [rdi+64]
        vfmadd231ps zmm5, zmm4, zmm20
        vmovups [rdi+64], zmm5
        add     rax, 64
        add     rdi, 128
        sub     ecx, 32
        jg      .h
.e:     ret
; final composite of row rdi: fb*(1-b) + b*norm*bloom -> film curve -> 8 bit
rt_row:
        push    rdi
        mov     rbx, rdi
        mov     rax, rsi
        imul    rax, rax, RT_TMP_BYTES
        lea     r8, [rt_tmp+64]
        add     r8, rax
        vmovss  xmm0, [rt_bloom]
        vucomiss xmm0, [rt_zero]
        je      .nob
        ; bloom weight, normalised by the sum of the pyramid's gains
        vmovss  xmm1, [rt_bloom_wide]
        vmovss  xmm2, [rt_one]
        vmovss  xmm3, [rt_one]
        mov     ecx, 6
.g:     vmulss  xmm3, xmm3, xmm1
        vaddss  xmm2, xmm2, xmm3
        dec     ecx
        jnz     .g
        vdivss  xmm20, xmm0, xmm2
        vbroadcastss zmm20, xmm20
        vmovss  xmm1, [rt_one]
        vsubss  xmm1, xmm1, xmm0
        vbroadcastss zmm22, xmm1
        xor     ebp, ebp
.pl:    imul    rax, rbp, PIX*4
        lea     rsi, [fbR]
        add     rsi, rax
        imul    rax, rbx, W*4
        add     rsi, rax
        mov     ecx, W*4                        ; scale the direct light
.sc:    sub     ecx, 64
        vmulps  zmm0, zmm22, [rsi+rcx]
        vmovups [rsi+rcx], zmm0
        jnz     .sc
        lea     r11, [bloomB]
        imul    rax, rbp, BLTOT*4
        add     r11, rax
        lea     rdx, [bl_tab]
        mov     edi, ebx
        mov     r12d, W
        call    bl_uprow
        inc     ebp
        cmp     ebp, 3
        jb      .pl
.nob:   mov     rdi, [rsp]
        imul    r8, rdi, W*4
        lea     r9, [fbR]
        add     r9, r8
        lea     r10, [fbG]
        add     r10, r8
        lea     r11, [fbB]
        add     r11, r8
        lea     r12, [rt_out]
        add     r12, r8
        vbroadcastss zmm23, [rt_exposure]
        vbroadcastss zmm24, [rt_contrast]
        vbroadcastss zmm25, [rt_sat]
        vbroadcastss zmm26, [rt_grain]
        vcvtsi2ss xmm0, xmm0, edi               ; vignette: 1 - v * r^4-ish, from squared radius
        vsubss  xmm0, xmm0, [rt_h2]
        vdivss  xmm0, xmm0, [rt_w2]
        vmulss  xmm0, xmm0, xmm0
        vbroadcastss zmm27, xmm0                ; y^2
        vbroadcastss zmm28, [rt_vig]
        mov     eax, [frame]                    ; grain seed
        imul    eax, eax, 0x3c6ef372
        imul    ecx, edi, 0x1b873593
        xor     eax, ecx
        vpbroadcastd zmm29, eax
        xor     ebp, ebp
.px:    vmovups zmm8, [r9+rbp*4]
        vmovups zmm9, [r10+rbp*4]
        vmovups zmm10, [r11+rbp*4]
        vpbroadcastd zmm0, ebp
        vpaddd  zmm30, zmm0, [rt_iotai]
        vcvtdq2ps zmm0, zmm30
        vsubps  zmm0, zmm0, [rt_w2]{1to16}
        vdivps  zmm0, zmm0, [rt_w2]{1to16}
        vfmadd213ps zmm0, zmm0, zmm27           ; r^2
        vmulps  zmm0, zmm0, zmm28
        vaddk   zmm0, zmm0, 1.0
        vmulps  zmm0, zmm0, zmm0
        vdivps  zmm31, zmm23, zmm0              ; exposure / (1+v r^2)^2, cos^4-like
        vmulps  zmm8, zmm8, zmm31
        vmulps  zmm9, zmm9, zmm31
        vmulps  zmm10, zmm10, zmm31
        ; AgX: inset, log2, sigmoid, outset (T. Sobotka's transform, B. Wrensch's polynomial fit)
        vmulk   zmm11, zmm8, 0.842479062253094
        vma231k zmm11, zmm9, 0.0784335999999992
        vma231k zmm11, zmm10, 0.0792237451477643
        vmulk   zmm12, zmm8, 0.0423282422610123
        vma231k zmm12, zmm9, 0.878468636469772
        vma231k zmm12, zmm10, 0.0791661274605434
        vmulk   zmm13, zmm8, 0.0423756549057051
        vma231k zmm13, zmm9, 0.0784336
        vma231k zmm13, zmm10, 0.879142973793104
%macro AGX 1
        vmovaps zmm0, %1
        call    vlog2
        vaddk   zmm0, zmm0, 12.47393
        vmulk   zmm0, zmm0, 0.0606060610
        vsat    zmm0
        vmovk   zmm1, 15.5
        vma213k zmm1, zmm0, -40.14
        vma213k zmm1, zmm0, 31.96
        vma213k zmm1, zmm0, -6.868
        vma213k zmm1, zmm0, 0.4298
        vma213k zmm1, zmm0, 0.1191
        vma213k zmm1, zmm0, -0.00232
        vmaxk   zmm0, zmm1, 1.0e-5
        vmovaps zmm1, zmm24
        call    vpow
        vmovaps %1, zmm0
%endmacro
        AGX     zmm11
        AGX     zmm12
        AGX     zmm13
        vmulk   zmm0, zmm11, 0.2126
        vma231k zmm0, zmm12, 0.7152
        vma231k zmm0, zmm13, 0.0722
        vsubps  zmm11, zmm11, zmm0
        vfmadd213ps zmm11, zmm25, zmm0
        vsubps  zmm12, zmm12, zmm0
        vfmadd213ps zmm12, zmm25, zmm0
        vsubps  zmm13, zmm13, zmm0
        vfmadd213ps zmm13, zmm25, zmm0
        vmulk   zmm8, zmm11, 1.19687900512017
        vma231k zmm8, zmm12, -0.0980208811401368
        vma231k zmm8, zmm13, -0.0990297440797205
        vmulk   zmm9, zmm11, -0.0528968517574562
        vma231k zmm9, zmm12, 1.15190312990417
        vma231k zmm9, zmm13, -0.0989611768448433
        vmulk   zmm10, zmm11, -0.0529716355144438
        vma231k zmm10, zmm12, -0.0980434501171241
        vma231k zmm10, zmm13, 1.15107367264116
        vaddps  zmm8, zmm8, [rt_lift]{1to16}
        vaddps  zmm9, zmm9, [rt_lift+4]{1to16}
        vaddps  zmm10, zmm10, [rt_lift+8]{1to16}
        vmulk   zmm8, zmm8, 255.0
        vmulk   zmm9, zmm9, 255.0
        vmulk   zmm10, zmm10, 255.0
        ; triangular grain, one draw for luminance and a smaller one per channel
        vpmulk  zmm0, zmm30, 0x9e3779b1
        vpxord  zmm0, zmm0, zmm29
        call    vhash
        vpandk  zmm1, zmm0, 0xffff
        vpsrld  zmm2, zmm0, 16
        vpaddd  zmm1, zmm1, zmm2
        vcvtdq2ps zmm14, zmm1
        vmulk   zmm14, zmm14, 1.52587890625e-5
        vsubk   zmm14, zmm14, 1.0               ; -1..1 triangular
        vmulps  zmm14, zmm14, zmm26
        vaddps  zmm8, zmm8, zmm14
        vaddps  zmm9, zmm9, zmm14
        vaddps  zmm10, zmm10, zmm14
        call    vhash
        vpandk  zmm1, zmm0, 0x3ff
        vcvtdq2ps zmm1, zmm1
        vma132k zmm1, zmm8, 0.0009765625
        vsubk   zmm8, zmm1, 0.5
        vpsrld  zmm1, zmm0, 10
        vpandk  zmm1, zmm1, 0x3ff
        vcvtdq2ps zmm1, zmm1
        vma132k zmm1, zmm9, 0.0009765625
        vsubk   zmm9, zmm1, 0.5
        vpsrld  zmm1, zmm0, 20
        vpandk  zmm1, zmm1, 0x3ff
        vcvtdq2ps zmm1, zmm1
        vma132k zmm1, zmm10, 0.0009765625
        vsubk   zmm10, zmm1, 0.5
%macro PK 1
        vmaxk   %1, %1, 0.0
        vmink   %1, %1, 255.0
        vcvtps2dq %1, %1
%endmacro
        PK      zmm8
        PK      zmm9
        PK      zmm10
        vpslld  zmm8, zmm8, 16
        vpslld  zmm9, zmm9, 8
        vpord   zmm8, zmm8, zmm9
        vpord   zmm8, zmm8, zmm10
        vmovdqu32 [r12+rbp*4], zmm8
        add     ebp, 16
        cmp     ebp, W
        jb      .px
        pop     rdi
        ret
        [section .rodata]
        align 4
rt_zero: dd 0.0
        __?SECT?__
rt_present:                                     ; lens, film stock, and out to stdout (bgr0)
        vmovss  xmm0, [rt_bloom]
        vucomiss xmm0, [rt_zero]
        je      .nb
        PFOR    bl_down, 3
.nb:    PFOR    rt_row, H
        lea     rsi, [rt_out]
        mov     rdx, PIX*4
.w:     mov     edi, 1
        mov     eax, 1
        syscall
        test    rax, rax
        jle     .quit
        add     rsi, rax
        sub     rdx, rax
        jnz     .w
        ret
.quit:  mov     edi, 1
        mov     eax, 231
        syscall
; ---- titles: score.bin may carry text masks: i32 count, then per title 8 words
; (byte offset of u8 mask, w, h, x, y in 1920x1080 pixels, f32 t_in, t_out, level) - added as light before the lens.
rt_title:
        mov     rax, [score_base]
        mov     ecx, [rax+28]
        test    ecx, ecx
        jz      .none
        push    rbx
        push    rbp
        push    r12
        push    r13
        lea     r12, [rax+rcx]
        mov     r13d, [r12]
        add     r12, 4
.t:     dec     r13d
        js      .end
        vmovss  xmm0, [timev]                   ; fade: 1.2 s in, 1.6 s out, smoothstep
        vsubss  xmm1, xmm0, [r12+20]
        vmulss  xmm1, xmm1, [tt_in]
        vmovss  xmm2, [r12+24]
        vsubss  xmm2, xmm2, xmm0
        vmulss  xmm2, xmm2, [tt_out]
        vminss  xmm1, xmm1, xmm2
        vminss  xmm1, xmm1, [rt_one]
        vxorps  xmm2, xmm2, xmm2
        vcomiss xmm1, xmm2
        jbe     .next
        vaddss  xmm2, xmm1, xmm1
        vmovss  xmm3, [tt_3]
        vsubss  xmm3, xmm3, xmm2
        vmulss  xmm3, xmm3, xmm1
        vmulss  xmm3, xmm3, xmm1
        vmulss  xmm3, xmm3, [r12+28]
        vmulss  xmm3, xmm3, [tt_255]
        vbroadcastss zmm20, xmm3                ; level
        vcvtsi2ss xmm4, xmm4, dword [tt_w]
        mov     eax, W
        vcvtsi2ss xmm5, xmm5, eax
        vdivss  xmm4, xmm4, xmm5                ; mask texels per output pixel
        vbroadcastss zmm21, xmm4
        mov     r8, [score_base]
        mov     eax, [r12]
        add     r8, rax                         ; mask
        xor     ebx, ebx
.y:     vcvtsi2ss xmm0, xmm0, ebx
        vaddss  xmm0, xmm0, [rt_half]
        vmulss  xmm0, xmm0, xmm21
        vcvttss2si eax, xmm0
        sub     eax, [r12+16]
        js      .ny
        cmp     eax, [r12+8]
        jge     .ny
        imul    eax, [r12+4]
        lea     r9, [r8+rax]
        imul    r10, rbx, W*4
        lea     r11, [fbR]
        add     r10, r11
        xor     ebp, ebp
.x:     vpbroadcastd zmm0, ebp
        vpaddd  zmm0, zmm0, [rt_iotai]
        vcvtdq2ps zmm0, zmm0
        vaddk   zmm0, zmm0, 0.5
        vmulps  zmm0, zmm0, zmm21
        vcvttps2dq zmm0, zmm0
        vpsubd  zmm0, zmm0, [r12+12]{1to16}
        vpcmpud k1, zmm0, [r12+4]{1to16}, 1
        kortestw k1, k1
        jz      .nx
        vpxord  zmm1, zmm1, zmm1
        vpgatherdd zmm1{k1}, [r9+zmm0]
        vpandk  zmm1, zmm1, 0xff
        vcvtdq2ps zmm1, zmm1
        vmulps  zmm1, zmm1, zmm20
        vaddps  zmm2, zmm1, [r10+rbp*4]
        vmovups [r10+rbp*4], zmm2
        vaddps  zmm2, zmm1, [r10+rbp*4+PIX*4]
        vmovups [r10+rbp*4+PIX*4], zmm2
        vaddps  zmm2, zmm1, [r10+rbp*4+PIX*8]
        vmovups [r10+rbp*4+PIX*8], zmm2
.nx:    add     ebp, 16
        cmp     ebp, W
        jb      .x
.ny:    inc     ebx
        cmp     ebx, H
        jb      .y
.next:  add     r12, 32
        jmp     .t
.end:   pop     r13
        pop     r12
        pop     rbp
        pop     rbx
.none:  ret
        [section .rodata]
        align 4
tt_in:  dd 0.8333333
tt_out: dd 0.625
tt_3:   dd 3.0
tt_255: dd 0.00392157
tt_w:   dd 1920
        __?SECT?__
; ================================================================================ entry
rt_atoi:                                        ; rdi = string -> eax
        xor     eax, eax
.l:     movzx   ecx, byte [rdi]
        sub     ecx, '0'
        cmp     ecx, 9
        ja      .e
        imul    eax, eax, 10
        add     eax, ecx
        inc     rdi
        jmp     .l
.e:     ret
        global  _start
_start: mov     r15, rsp                        ; argc, argv
        and     rsp, -64
        ldmxcsr [rt_csr]
        mov     eax, H/2
        vcvtsi2ss xmm0, xmm0, eax
        vmovss  [rt_h2], xmm0
        mov     eax, W/2
        vcvtsi2ss xmm0, xmm0, eax
        vmovss  [rt_w2], xmm0
        cmp     qword [r15], 5
        jb      rt_die
        mov     rdi, [r15+24]
        call    rt_atoi
        mov     [rt_first], eax
        mov     rdi, [r15+32]
        call    rt_atoi
        mov     [rt_last], eax
        mov     rdi, [r15+40]
        call    rt_atoi
        test    eax, eax
        jnz     .ok
        inc     eax
.ok:    mov     [rt_every], eax
        cmp     qword [r15], 6
        jb      .nt
        mov     rdi, [r15+48]
        call    rt_atoi
        mov     [rt_nthreads], eax
.nt:    mov     rdi, [r15+16]
        call    rt_load
        mov     [score_base], rax
        cmp     dword [rax], 0x4b544f4e         ; "NOTK"
        jne     rt_die
        mov     ecx, [rax+8]
        mov     [score_nf], ecx
        mov     ecx, [rax+12]
        mov     [score_nch], ecx
        mov     ecx, [rax+16]
        mov     [score_nev], ecx
        mov     ecx, [rax+20]
        add     rcx, rax
        mov     [lanes_base], rcx
        mov     [lane_ptr], rcx
        mov     ecx, [rax+24]
        add     rcx, rax
        mov     [events_ptr], rcx
        call    rt_spawn
        call    film_init
.frame: mov     eax, [frame]
        cmp     eax, [rt_last]
        jae     .end
        vcvtsi2ss xmm0, xmm0, eax
        vdivss  xmm0, xmm0, [rt_fpsf]
        vmovss  [timev], xmm0
        mov     ecx, [score_nf]
        dec     ecx
        cmp     eax, ecx
        cmova   eax, ecx
        mov     ecx, [score_nch]
        imul    rax, rcx
        shl     rax, 2
        add     rax, [lanes_base]
        mov     [lane_ptr], rax
        call    film_step
        mov     eax, [frame]
        sub     eax, [rt_first]
        jb      .skip
        xor     edx, edx
        div     dword [rt_every]
        test    edx, edx
        jnz     .skip
        call    film_draw
        call    rt_title
        call    rt_present
.skip:  inc     dword [frame]
        jmp     .frame
.end:   xor     edi, edi
        mov     eax, 231
        syscall
        [section .rodata]
        align 4
rt_fpsf: dd 30.0
        __?SECT?__

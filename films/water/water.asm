; water.asm - III, WATER.  A pool, 3.2 m by 1.8 m, 25 cm deep; an old floor; every piano note is one raindrop.
;
;   waves    every standing mode of the pool (1024 x 512) is its own oscillator with water's true dispersion,
;            w^2 = (g k + (sigma/rho) k^3) tanh(k d); a drop pushes all of them at the exact instant of its note.
;            An inverse cosine transform (our own FFT) sums them: that sum is the interference, and nobody plans it.
;   light    2.4 M photons a frame go through that surface by Snell's law and land on the floor, three colours apart
;   floor    a worn mosaic in wave-scales, laid stone by stone in code; five gold discs, four where the tune lands
;   picture  camera rays -> surface -> Fresnel -> sky (clouds, trees, a branch) and floor; or the other way, from below
        %include "lib/rt.inc"
        %include "water/build/lanes.inc"
%define M       1024
%define N       512
%define MS      (M+16)                  ; row stride, floats
%define LX      3.2
%define LY      1.8
%define DEP     0.25
%define GW      2048                    ; dense surface window (slopes) and floor light map
%define GH      1152
%define TW      4096                    ; floor stone texture
%define TH      2304
%define EN      2048                    ; sky map (stereographic)
%define BUFB    (M*64)                  ; re -> im distance in FFT buffers
%define CMAXQ   4.0
%define CQ21    511.75                  ; 2047/4
%define CQ10    255.75
%define EQ21    787.3077                ; 2047/2.6
%define EQ10    393.4615
; sqrt of the brightest caustic the map can hold

%define Z(n)    zmm %+ %eval(n)
%define RR(n)   r %+ %eval(n)
%macro ALLOC 2
        mov     rdi, %2
        call    rt_alloc
        mov     [%1], rax
%endmacro
%macro BCI 2                            ; broadcast int reg + iota
        vpbroadcastd %1, %2
        vpaddd  %1, %1, [rt_iotai]
%endmacro

        section .bss
        alignb 8
pOm:    resq 1
pGam:   resq 1
pRr:    resq 1
pRi:    resq 1
pCr:    resq 1
pCi:    resq 1
pF0:    resq 1
pF1:    resq 1
pBuf:   resq 1
pTmp:   resq 1                          ; per-thread mirrored rows
pS0:    resq 1                          ; packed slopes, shutter open / close
pS1:    resq 1
pHh:    resq 1                          ; height
pAcc:   resq 1                          ; photon accumulators (per thread, 3 planes)
pSum:   resq 1
pCau:   resq 1                          ; packed floor light
pTex:   resq 1                          ; packed floor stone
pSky:   resq 1                          ; sky layers
pEnv:   resq 1                          ; lit sky, packed
        alignb 64
twr:    resd M/2                        ; e^{2 pi i p/M}
twi:    resd M/2
dxr:    resd M                          ; DCT twiddles * 1/2
dxi:    resd M
dyr:    resd M
dyi:    resd M
pfx:    resd M                          ; B-spline prefilters
pfy:    resd M
xidx:   resd GW                         ; relative tap index
xw:     resd GW*8                       ; 4 weights + 4 derivative weights per node (block-interleaved)
xbase:  resd GW/16
%define MAXD 32
dcos:   resd M*MAXD
dparm:  resd 8*MAXD                     ; R^2/4, amp, tau, y
ndrop:  resd 1
evi:    resd 1                          ; next event
lastshot: resd 1
xdamp:  resd 1
fftn:   resd 1
swx:    resd 1
swy:    resd 1
sww:    resd 1
fwx:    resd 1
fwy:    resd 1
fww:    resd 1
sunv:   resd 4                          ; direction light travels
shotch: resd 1

        section .text
; ================================================================================ init
film_init:
        ALLOC   pOm,  N*MS*4
        ALLOC   pGam, N*MS*4
        ALLOC   pRr,  N*MS*4
        ALLOC   pRi,  N*MS*4
        ALLOC   pCr,  N*MS*4
        ALLOC   pCi,  N*MS*4
        ALLOC   pF0,  N*MS*4
        ALLOC   pF1,  N*MS*4
        ALLOC   pBuf, MAXT*BUFB*4
        ALLOC   pTmp, MAXT*4*4096*4
        ALLOC   pS0,  GW*GH*4
        ALLOC   pS1,  GW*GH*4
        ALLOC   pHh,  GW*GH*4
        mov     eax, [rt_nthreads]
        imul    rax, rax, GW*GH*4*3
        ALLOC   pAcc, rax
        ALLOC   pSum, GW*GH*4*3+8192
        add     qword [pSum], 4096
        ALLOC   pCau, GW*GH*4
        ALLOC   pTex, TW*TH*4
        ALLOC   pSky, EN*EN*4
        ALLOC   pEnv, EN*EN*4
        mov     dword [lastshot], -1
        ; FFT twiddles
        xor     ebx, ebx
.tw:    BCI     zmm0, ebx
        vcvtdq2ps zmm0, zmm0
        vmulk   zmm0, zmm0, 0.006135923151542565        ; 2 pi / 1024
        call    vsincos
        lea     rax, [twi]
        vmovaps [rax+rbx*4], zmm0
        lea     rax, [twr]
        vmovaps [rax+rbx*4], zmm1
        add     ebx, 16
        cmp     ebx, M/2
        jb      .tw
        ; DCT twiddles e^{i pi k / 2L}/2 and prefilters 3/(2+cos(pi k/L))
%macro DTW 5                                            ; r, i, pf, L, pi/L literal
        xor     ebx, ebx
%%l:    BCI     zmm8, ebx
        vcvtdq2ps zmm8, zmm8
        vmulk   zmm0, zmm8, %5
        vmulk   zmm0, zmm0, 0.5
        call    vsincos
        vmulk   zmm0, zmm0, 0.5
        vmulk   zmm1, zmm1, 0.5
        lea     rax, [%2]
        vmovaps [rax+rbx*4], zmm0
        lea     rax, [%1]
        vmovaps [rax+rbx*4], zmm1
        vmulk   zmm0, zmm8, %5
        call    vcos
        vaddk   zmm0, zmm0, 2.0
        vmovk   zmm1, 3.0
        vdivps  zmm0, zmm1, zmm0
        lea     rax, [%3]
        vmovaps [rax+rbx*4], zmm0
        add     ebx, 16
        cmp     ebx, %4
        jb      %%l
%endmacro
        DTW     dxr, dxi, pfx, M, 3.067961575771282e-3
        DTW     dyr, dyi, pfy, N, 6.135923151542565e-3
        PFOR    init_row, N
        PFOR    sky_bake, EN
        call    branch_bake
        ret
; K^2 for modes (row zmm20 = ky^2), column block ebp -> zmm0 = kx^2+ky^2
%macro K2 1
        BCI     %1, ebp
        vcvtdq2ps %1, %1
        vmulk   %1, %1, 0.9817477042468103              ; pi / 3.2
        vfmadd213ps %1, %1, zmm20
%endmacro
%macro KY2 1                                            ; from edi -> zmm20
        vcvtsi2ss xmm0, xmm0, edi
        vmulss  xmm0, xmm0, [kpiy]
        vmulss  xmm0, xmm0, xmm0
        vbroadcastss %1, xmm0
%endmacro
        section .rodata
        align 4
kpiy:   dd 1.7453292519943295                           ; pi / 1.8
        section .text
init_row:
        imul    r12, rdi, MS*4
        KY2     zmm20
        xor     ebp, ebp
.x:     K2      zmm21
        vsqrtps zmm22, zmm21                            ; K
        vmulk   zmm0, zmm22, 0.5
        call    vexp
        vaddk   zmm0, zmm0, 1.0
        vmovk   zmm1, 2.0
        vdivps  zmm0, zmm1, zmm0
        vmovk   zmm1, 1.0
        vsubps  zmm23, zmm1, zmm0                       ; tanh(K d)
        vmulk   zmm0, zmm21, 7.3e-5
        vaddk   zmm0, zmm0, 9.81
        vmulps  zmm0, zmm0, zmm22
        vmulps  zmm0, zmm0, zmm23
        vsqrtps zmm24, zmm0                             ; omega
        vmulk   zmm25, zmm21, 1.5e-6                    ; viscosity, skin, floor
        vma231k zmm25, zmm22, 0.0011
        vaddk   zmm25, zmm25, 0.10
        mov     rax, [pOm]
        add     rax, r12
        vmovups [rax+rbp*4], zmm24
        mov     rax, [pGam]
        add     rax, r12
        vmovups [rax+rbp*4], zmm25
        vmulk   zmm0, zmm25, -0.016666666667
        call    vexp
        vmovaps zmm26, zmm0
        vmulk   zmm0, zmm24, 0.016666666667
        call    vsincos
        vmulps  zmm0, zmm0, zmm26
        vmulps  zmm1, zmm1, zmm26
        mov     rax, [pRi]
        add     rax, r12
        vmovups [rax+rbp*4], zmm0
        mov     rax, [pRr]
        add     rax, r12
        vmovups [rax+rbp*4], zmm1
        add     ebp, 16
        cmp     ebp, M
        jb      .x
        ret
; ================================================================================ the pool
film_step:
        ; previews that start late only need the last 16 s of waves (a run from frame 0 never takes this path)
        mov     eax, [frame]
        add     eax, 480
        cmp     eax, [rt_first]
        jae     .sim
        mov     r13d, [evi]
.sk:    cmp     r13d, [score_nev]
        jae     .ske
        mov     rax, r13
        shl     rax, 5
        add     rax, [events_ptr]
        vmovss  xmm0, [rax]
        vucomiss xmm0, [timev]
        ja      .ske
        inc     r13d
        jmp     .sk
.ske:   mov     [evi], r13d
        ret
.sim:
        ; collect the drops that fell since the last frame
        mov     dword [ndrop], 0
        mov     r12, [events_ptr]
        mov     r13d, [evi]
.ev:    cmp     r13d, [score_nev]
        jae     .evd
        mov     rax, r13
        shl     rax, 5
        add     rax, r12
        vmovss  xmm0, [rax]
        vucomiss xmm0, [timev]
        ja      .evd
        mov     ebx, [ndrop]
        cmp     ebx, MAXD
        jae     .evd
        ; event: t, R, H, vel, track, x, y, size
        vmovss  xmm1, [timev]
        vsubss  xmm1, xmm1, xmm0                        ; tau
        mov     ecx, ebx
        shl     ecx, 5
        lea     r8, [dparm]
        add     r8, rcx
        vmovss  xmm2, [rax+4]
        vmulss  xmm3, xmm2, xmm2                        ; R^2
        vmulss  xmm4, xmm3, [rax+8]
        vmulss  xmm4, xmm4, [kampl]                     ; -pi*4/(LX LY) R^2 H
        LANESS  xmm5, L_dropgain
        vmulss  xmm4, xmm4, xmm5
        vmulss  xmm3, xmm3, [kq]
        vmovss  [r8], xmm3
        vmovss  [r8+4], xmm4
        vmovss  [r8+8], xmm1
        vmovss  xmm2, [rax+24]
        vmovss  [r8+12], xmm2
        vbroadcastss zmm20, [rax+20]
        vmulk   zmm20, zmm20, 0.9817477042468103        ; pi x / LX
        imul    r9, rbx, M*4
        lea     r10, [dcos]
        add     r9, r10
        xor     ebp, ebp
.cx:    BCI     zmm0, ebp
        vcvtdq2ps zmm0, zmm0
        vmulps  zmm0, zmm0, zmm20
        call    vcos
        vmovups [r9+rbp*4], zmm0
        add     ebp, 16
        cmp     ebp, M
        jb      .cx
        vmovss  xmm0, [r9]
        vmulss  xmm0, xmm0, [rt_half]
        vmovss  [r9], xmm0
        inc     dword [ndrop]
        inc     r13d
        jmp     .ev
.evd:   mov     [evi], r13d
        LANESS  xmm0, L_damp
        vmulss  xmm0, xmm0, [kmdt]
        call    vexp
        vmovss  [xdamp], xmm0
        PFOR    step_row, N
        ret
        section .rodata
        align 4
kampl:  dd -2.1816615649929116                          ; -4 pi/(3.2*1.8)
kq:     dd 0.25
kmdt:   dd -0.0333333333
        section .text
step_row:                                               ; rotate every mode of row rdi one frame on, add the new drops
        mov     r12, rdi
        imul    r11, rdi, MS*4
        mov     r8, [pCr]
        add     r8, r11
        mov     r9, [pCi]
        add     r9, r11
        mov     r10, [pRr]
        add     r10, r11
        mov     rdx, [pRi]
        add     rdx, r11
        vbroadcastss zmm10, [xdamp]
        mov     ecx, M*4
.r:     sub     ecx, 64
        vmovups zmm0, [r10+rcx]
        vmovups zmm1, [rdx+rcx]
        vmulps  zmm2, zmm0, zmm0
        vfnmadd231ps zmm2, zmm1, zmm1
        vmulps  zmm3, zmm0, zmm1
        vaddps  zmm3, zmm3, zmm3                        ; full-frame rotor
        vmulps  zmm2, zmm2, zmm10
        vmulps  zmm3, zmm3, zmm10
        vmovups zmm4, [r8+rcx]
        vmovups zmm5, [r9+rcx]
        vmulps  zmm6, zmm4, zmm2
        vfnmadd231ps zmm6, zmm5, zmm3
        vmulps  zmm7, zmm4, zmm3
        vfmadd231ps zmm7, zmm5, zmm2
        vmovups [r8+rcx], zmm6
        vmovups [r9+rcx], zmm7
        jnz     .r
        mov     r13d, [ndrop]
        test    r13d, r13d
        jz      .e
        KY2     zmm20
        mov     rbx, [pOm]
        add     rbx, r11
        mov     r14, [pGam]
        add     r14, r11
.d:     dec     r13d
        js      .e
        mov     eax, r13d
        shl     eax, 5
        lea     rsi, [dparm]
        add     rsi, rax
        vbroadcastss zmm21, [rsi]                       ; R^2/4
        vmulss  xmm0, xmm20, xmm21
        vucomiss xmm0, [k18]
        ja      .d
        vcvtsi2ss xmm0, xmm0, r12d
        vmulss  xmm0, xmm0, [kpiy]
        vmulss  xmm0, xmm0, [rsi+12]
        call    vcos
        vmulss  xmm0, xmm0, [rsi+4]
        test    r12d, r12d
        jnz     .nz
        vmulss  xmm0, xmm0, [rt_half]
.nz:    vbroadcastss zmm22, xmm0
        vbroadcastss zmm23, [rsi+8]                     ; tau
        mov     r15d, r13d
        imul    r15, r15, M*4
        lea     rax, [dcos]
        add     r15, rax
        xor     ebp, ebp
.m:     K2      zmm24
        vmulps  zmm24, zmm24, zmm21                     ; q = K^2 R^2/4
        vcmpk   k1, zmm24, lt, 18.0
        kortestw k1, k1
        jz      .d
        vmovups zmm0, [r14+rbp*4]
        vfmadd213ps zmm0, zmm23, zmm24
        vneg    zmm0, zmm0
        call    vexp
        vmulps  zmm0, zmm0, zmm24
        vmulps  zmm0, zmm0, zmm22
        vmulps  zmm25, zmm0, [r15+rbp*4]
        vmulps  zmm0, zmm23, [rbx+rbp*4]
        call    vsincos
        vfmadd213ps zmm0, zmm25, [r9+rbp*4]
        vfmadd213ps zmm1, zmm25, [r8+rbp*4]
        vmovups [r9+rbp*4], zmm0
        vmovups [r8+rbp*4], zmm1
        add     ebp, 16
        cmp     ebp, M
        jb      .m
        jmp     .d
.e:     ret
        section .rodata
        align 4
k18:    dd 18.0
        section .text
; ================================================================================ cosine transform
; sixteen transforms side by side: buffers are [n][16] re, then im BUFB further on.
; fft16(rdi = x, rsi = y, ecx = n): Stockham radix 2, sign +. -> rdi = where the result is
fft16:  mov     r9d, 64                                 ; s * 64
        mov     r11d, ecx
        shl     r11, 5                                  ; n/2 * 64
        mov     r10d, M
        xor     edx, edx
        mov     eax, r10d
        div     ecx
        mov     r10d, eax                               ; twiddle stride
.st:    shr     ecx, 1                                  ; m
        jz      .done
        xor     r8d, r8d                                ; p * stride
        mov     r12, rdi
        mov     r13, rsi
        mov     r14d, ecx
.p:     lea     rax, [twr]
        vbroadcastss zmm8, [rax+r8*4]
        lea     rax, [twi]
        vbroadcastss zmm9, [rax+r8*4]
        lea     rdx, [r13+r9]
        xor     eax, eax
.q:     vmovaps zmm0, [r12+rax]
        vmovaps zmm1, [r12+rax+BUFB]
        lea     r15, [r12+r11]
        vmovaps zmm2, [r15+rax]
        vmovaps zmm3, [r15+rax+BUFB]
        vaddps  zmm4, zmm0, zmm2
        vaddps  zmm5, zmm1, zmm3
        vsubps  zmm0, zmm0, zmm2
        vsubps  zmm1, zmm1, zmm3
        vmovaps [r13+rax], zmm4
        vmovaps [r13+rax+BUFB], zmm5
        vmulps  zmm2, zmm0, zmm8
        vfnmadd231ps zmm2, zmm1, zmm9
        vmulps  zmm3, zmm0, zmm9
        vfmadd231ps zmm3, zmm1, zmm8
        vmovaps [rdx+rax], zmm2
        vmovaps [rdx+rax+BUFB], zmm3
        add     rax, 64
        cmp     rax, r9
        jb      .q
        add     r12, r9
        lea     r13, [r13+r9*2]
        add     r8d, r10d
        dec     r14d
        jnz     .p
        xchg    rdi, rsi
        add     r9, r9
        add     r10d, r10d
        jmp     .st
.done:  ret
; dct16(rdi = a, rsi = scratch, ecx = n, r8 = twr/i tables r, r9 = i): a_k -> samples at (j+1/2), left at rdi in natural order
dct16:
        ; V_0 = a_0 ; V_k = tw_k (a_k - i a_{n-k})
        vmovaps zmm0, [rdi]
        vmovaps zmm1, [rdi+BUFB]
        vmovaps [rsi], zmm0
        vmovaps [rsi+BUFB], zmm1
        mov     eax, 1
        mov     edx, ecx
        dec     edx
.v:     mov     r10d, eax
        shl     r10, 6
        mov     r11d, edx
        shl     r11, 6
        vmovaps zmm0, [rdi+r10]
        vaddps  zmm0, zmm0, [rdi+r11+BUFB]
        vmovaps zmm1, [rdi+r10+BUFB]
        vsubps  zmm1, zmm1, [rdi+r11]
        vbroadcastss zmm2, [r8+rax*4]
        vbroadcastss zmm3, [r9+rax*4]
        vmulps  zmm4, zmm0, zmm2
        vfnmadd231ps zmm4, zmm1, zmm3
        vmulps  zmm5, zmm0, zmm3
        vfmadd231ps zmm5, zmm1, zmm2
        vmovaps [rsi+r10], zmm4
        vmovaps [rsi+r10+BUFB], zmm5
        inc     eax
        dec     edx
        cmp     eax, ecx
        jb      .v
        xchg    rdi, rsi
        push    rcx
        call    fft16
        pop     rcx
        ; z -> y : y[2j] = z[j], y[2j+1] = z[n-1-j]
        mov     edx, ecx
        shl     rdx, 6                                  ; end offset
        xor     eax, eax
        xor     r10d, r10d
.o:     sub     rdx, 64
        vmovaps zmm0, [rdi+rax]
        vmovaps zmm1, [rdi+rax+BUFB]
        vmovaps zmm2, [rdi+rdx]
        vmovaps zmm3, [rdi+rdx+BUFB]
        vmovaps [rsi+r10], zmm0
        vmovaps [rsi+r10+BUFB], zmm1
        vmovaps [rsi+r10+64], zmm2
        vmovaps [rsi+r10+64+BUFB], zmm3
        add     rax, 64
        sub     r10, -128
        cmp     rax, rdx
        jb      .o
        mov     rdi, rsi
        ret
%macro T4 4                                             ; helper: interleave pairs
%endmacro
%macro TRANS16 0                                        ; zmm0-15 rows -> columns (zmm0-15), uses zmm16-31
%assign i 0
%rep 8
%assign a i*2
%assign b i*2+1
        vunpcklps Z(16+a), Z(a), Z(b)
        vunpckhps Z(16+b), Z(a), Z(b)
%assign i i+1
%endrep
%assign i 0
%rep 4
%assign a i*4
        vunpcklpd Z(a), Z(16+a), Z(18+a)
        vunpckhpd Z(a+1), Z(16+a), Z(18+a)
        vunpcklpd Z(a+2), Z(17+a), Z(19+a)
        vunpckhpd Z(a+3), Z(17+a), Z(19+a)
%assign i i+1
%endrep
%assign i 0
%rep 4
        vshuff32x4 Z(16+i), Z(i), Z(4+i), 0x88
        vshuff32x4 Z(20+i), Z(i), Z(4+i), 0xdd
        vshuff32x4 Z(24+i), Z(8+i), Z(12+i), 0x88
        vshuff32x4 Z(28+i), Z(8+i), Z(12+i), 0xdd
%assign i i+1
%endrep
%assign i 0
%rep 4
        vshuff32x4 Z(i), Z(16+i), Z(24+i), 0x88
        vshuff32x4 Z(8+i), Z(16+i), Z(24+i), 0xdd
        vshuff32x4 Z(4+i), Z(20+i), Z(28+i), 0x88
        vshuff32x4 Z(12+i), Z(20+i), Z(28+i), 0xdd
%assign i i+1
%endrep
%endmacro
synth_x:                                                ; rows 16*rdi .. +15, along x
        imul    rbx, rdi, 16*MS*4                       ; byte offset of the first row
        imul    rax, rsi, BUFB*4
        mov     rbp, [pBuf]
        add     rbp, rax
        mov     r8, [pCr]
        add     r8, rbx
        mov     r9, [pCi]
        add     r9, rbx
        mov     r10, [pRr]
        add     r10, rbx
        mov     r11, [pRi]
        add     r11, rbx
        xor     ecx, ecx                                ; column byte offset
.c:     lea     rax, [pfx]
        mov     r12, rcx
        shl     r12, 4                                  ; buffer offset
%assign i 0
%rep 16
        vmovups Z(i), [r8+rcx+i*MS*4]
        vmulps  Z(i), Z(i), [rax+rcx]
%assign i i+1
%endrep
        TRANS16
%assign i 0
%rep 16
        vmovaps [rbp+r12+i*64], Z(i)
%assign i i+1
%endrep
%assign i 0
%rep 16
        vmovups Z(i), [r8+rcx+i*MS*4]
        vmulps  Z(i), Z(i), [r10+rcx+i*MS*4]
        vmovups zmm31, [r9+rcx+i*MS*4]
        vfnmadd231ps Z(i), zmm31, [r11+rcx+i*MS*4]
        vmulps  Z(i), Z(i), [rax+rcx]
%assign i i+1
%endrep
        TRANS16
%assign i 0
%rep 16
        vmovaps [rbp+r12+i*64+BUFB], Z(i)
%assign i i+1
%endrep
        add     ecx, 64
        cmp     ecx, M*4
        jb      .c
        push    rbx
        mov     rdi, rbp
        lea     rsi, [rbp+BUFB*2]
        mov     ecx, M
        lea     r8, [dxr]
        lea     r9, [dxi]
        call    dct16
        pop     rbx
        mov     r8, [pF0]
        add     r8, rbx
        mov     r9, [pF1]
        add     r9, rbx
        xor     ecx, ecx
.w:     mov     r12, rcx
        shl     r12, 4
%assign i 0
%rep 16
        vmovaps Z(i), [rdi+r12+i*64]
%assign i i+1
%endrep
        TRANS16
%assign i 0
%rep 16
        vmovups [r8+rcx+i*MS*4], Z(i)
%assign i i+1
%endrep
%assign i 0
%rep 16
        vmovaps Z(i), [rdi+r12+i*64+BUFB]
%assign i i+1
%endrep
        TRANS16
%assign i 0
%rep 16
        vmovups [r9+rcx+i*MS*4], Z(i)
%assign i i+1
%endrep
        add     ecx, 64
        cmp     ecx, M*4
        jb      .w
        ret
synth_y:                                                ; columns 16*rdi .. +15, along y
        mov     rbx, rdi
        shl     rbx, 6
        imul    rax, rsi, BUFB*4
        mov     rbp, [pBuf]
        add     rbp, rax
        mov     r8, [pF0]
        add     r8, rbx
        mov     r9, [pF1]
        add     r9, rbx
        xor     ecx, ecx
        xor     edx, edx
        lea     rax, [pfy]
.l:     vbroadcastss zmm2, [rax+rcx*4]
        vmulps  zmm0, zmm2, [r8+rdx]
        vmulps  zmm1, zmm2, [r9+rdx]
        mov     r10d, ecx
        shl     r10, 6
        vmovaps [rbp+r10], zmm0
        vmovaps [rbp+r10+BUFB], zmm1
        add     rdx, MS*4
        inc     ecx
        cmp     ecx, N
        jb      .l
        push    rbx
        mov     rdi, rbp
        lea     rsi, [rbp+BUFB*2]
        mov     ecx, N
        lea     r8, [dyr]
        lea     r9, [dyi]
        call    dct16
        pop     rbx
        mov     r8, [pF0]
        add     r8, rbx
        mov     r9, [pF1]
        add     r9, rbx
        xor     ecx, ecx
        xor     edx, edx
.s:     vmovaps zmm0, [rdi+rcx]
        vmovaps zmm1, [rdi+rcx+BUFB]
        vmovups [r8+rdx], zmm0
        vmovups [r9+rdx], zmm1
        add     rdx, MS*4
        add     rcx, 64
        cmp     rcx, N*64
        jb      .s
        ret
%include "water/light.inc"
%include "water/floor.inc"
%include "water/sky.inc"
%include "water/shade.inc"
%include "water/drops.inc"

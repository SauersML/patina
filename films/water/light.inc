; packing: three square roots (0..q) into 11:11:10, with dither from the noise the film adds later
%macro PK111110 5                                       ; r g b, 2047/q, 1023/q
        vmulk   %1, %1, %4
        vmulk   %2, %2, %4
        vmulk   %3, %3, %5
        vmink   %1, %1, 2047.0
        vmink   %2, %2, 2047.0
        vmink   %3, %3, 1023.0
        vcvtps2dq %1, %1
        vcvtps2dq %2, %2
        vcvtps2dq %3, %3
        vpslld  %1, %1, 21
        vpslld  %2, %2, 10
        vpord   %1, %1, %2
        vpord   %1, %1, %3
%endmacro
; light.inc - the moving surface resampled to the shot's window (cubic B-splines), and sunlight traced through it
        section .rodata
        align 4
kdxi:   dd 320.0                                        ; M / LX
kdyi:   dd 284.44444444444446                           ; N / LY
kgwi:   dd 0.00048828125                                ; 1/GW
krev:   dd 15,14,13,12,11,10,9,8,7,6,5,4,3,2,1,0
        section .text
; B-spline weights for fraction zmm0 -> zmm1..4 values, zmm5..8 derivatives
%macro BSW 0
        vmovk   zmm9, 1.0
        vsubps  zmm10, zmm9, zmm0                       ; 1-f
        vmulps  zmm11, zmm10, zmm10
        vmulps  zmm12, zmm0, zmm0
        vmulps  zmm1, zmm11, zmm10
        vmulk   zmm1, zmm1, 0.16666666667
        vmulps  zmm4, zmm12, zmm0
        vmulk   zmm4, zmm4, 0.16666666667
        vmulk   zmm2, zmm0, 0.5
        vsubk   zmm2, zmm2, 1.0
        vmulps  zmm2, zmm2, zmm12
        vaddk   zmm2, zmm2, 0.66666666667
        vsubps  zmm3, zmm9, zmm1
        vsubps  zmm3, zmm3, zmm2
        vsubps  zmm3, zmm3, zmm4
        vmulk   zmm5, zmm11, -0.5
        vmulk   zmm8, zmm12, 0.5
        vmulk   zmm6, zmm12, 1.5
        vma231k zmm6, zmm0, -2.0
        vaddps  zmm7, zmm5, zmm6
        vaddps  zmm7, zmm7, zmm8
        vneg    zmm7, zmm7
%endmacro
win_setup:                                              ; horizontal taps for every node of the window
        push    rbp
        vmovss  xmm0, [sww]
        vmulss  xmm0, xmm0, [kgwi]
        vmulss  xmm0, xmm0, [kdxi]
        vbroadcastss zmm20, xmm0                        ; cells per node
        vmovss  xmm0, [swx]
        vmulss  xmm0, xmm0, [kdxi]
        vsubss  xmm0, xmm0, [rt_half]
        vbroadcastss zmm21, xmm0
        xor     ebp, ebp
.l:     BCI     zmm0, ebp
        vcvtdq2ps zmm0, zmm0
        vaddk   zmm0, zmm0, 0.5
        vfmadd213ps zmm0, zmm20, zmm21
        vfloor  zmm1, zmm0
        vsubps  zmm0, zmm0, zmm1
        vcvtps2dq zmm1, zmm1
        vpaddk  zmm1, zmm1, 1023                        ; first tap (cell-1), in the mirrored row
        vmovd   eax, xmm1
        vpbroadcastd zmm2, eax
        vpsubd  zmm1, zmm1, zmm2
        lea     rcx, [xbase]
        mov     edx, ebp
        shr     edx, 4
        mov     [rcx+rdx*4], eax
        lea     rcx, [xidx]
        vmovdqa32 [rcx+rbp*4], zmm1
        BSW
        lea     rcx, [xw]
        mov     edx, ebp
        shl     rdx, 5
        add     rcx, rdx
%assign i 0
%rep 8
        vmovaps [rcx+i*64], Z(i+1)
%assign i i+1
%endrep
        add     ebp, 16
        cmp     ebp, GW
        jb      .l
        pop     rbp
        ret
%define TMPR (4096*4)
win_row:                                                ; row rdi of the window: slopes at both shutter times, height
        push    rdi
        sub     rsp, 72
        imul    rax, rsi, TMPR*4
        mov     rbp, [pTmp]
        add     rbp, rax
        vcvtsi2ss xmm0, xmm0, edi
        vaddss  xmm0, xmm0, [rt_half]
        vmulss  xmm0, xmm0, [sww]
        vmulss  xmm0, xmm0, [kgwi]
        vaddss  xmm0, xmm0, [swy]
        vmulss  xmm0, xmm0, [kdyi]
        vsubss  xmm0, xmm0, [rt_half]
        vbroadcastss zmm0, xmm0
        vfloor  zmm1, zmm0
        vsubps  zmm0, zmm0, zmm1
        vcvttss2si ebx, xmm1
        dec     ebx
        BSW                                             ; zmm1-4 w, 5-8 dw
        vmovups [rsp], zmm0
%assign i 0
%rep 4
        lea     eax, [ebx+i]                            ; mirrored row -> r8..r11
        cdq
        xor     eax, edx                                ; i<0 -> -1-i
        cmp     eax, N
        jb      .k%[i]
        neg     eax
        add     eax, 2*N-1
.k%[i]:
        imul    rax, rax, MS*4
        mov     RR(8+i), rax
%assign i i+1
%endrep
        mov     r12, [pF0]
        mov     r13, [pF1]
        xor     ecx, ecx
        vmovdqu32 zmm31, [krev]
        lea     rdx, [rbp+2047*4-15*4]                  ; mirror writes: right
        lea     rsi, [rbp+1023*4-15*4]                  ; and left
.v:
%assign f 0
%rep 2
        vmulps  zmm16, zmm1, [RR(12+f)+r8]
        vmulps  zmm17, zmm5, [RR(12+f)+r8]
        vfmadd231ps zmm16, zmm2, [RR(12+f)+r9]
        vfmadd231ps zmm17, zmm6, [RR(12+f)+r9]
        vfmadd231ps zmm16, zmm3, [RR(12+f)+r10]
        vfmadd231ps zmm17, zmm7, [RR(12+f)+r10]
        vfmadd231ps zmm16, zmm4, [RR(12+f)+r11]
        vfmadd231ps zmm17, zmm8, [RR(12+f)+r11]
        vmovups [rbp+rcx+4096+f*2*TMPR], zmm16
        vmovups [rbp+rcx+4096+f*2*TMPR+TMPR], zmm17
        vpermps zmm16, zmm31, zmm16
        vpermps zmm17, zmm31, zmm17
        vmovups [rsi+f*2*TMPR], zmm16
        vmovups [rsi+f*2*TMPR+TMPR], zmm17
        vmovups [rdx+4096+f*2*TMPR], zmm16
        vmovups [rdx+4096+f*2*TMPR+TMPR], zmm17
%assign f f+1
%endrep
        add     r8, 64
        add     r9, 64
        add     r10, 64
        add     r11, 64
        sub     rsi, 64
        sub     rdx, 64
        add     ecx, 64
        cmp     ecx, M*4
        jb      .v
        mov     rdi, [rsp+72]
        imul    rdi, rdi, GW*4
        mov     r8, [pS0]
        add     r8, rdi
        mov     r9, [pS1]
        add     r9, rdi
        mov     r10, [pHh]
        add     r10, rdi
        lea     r11, [xbase]
        lea     r12, [xw]
        lea     r13, [xidx]
        vmovk   zmm30, 10485440.0
        vmovk   zmm29, 9320391.0
        vmovk   zmm28, 1.0
        vpternlogd zmm27, zmm27, zmm27, 255
        vpsrld  zmm27, zmm27, 31                        ; int 1
        vmovk   zmm26, 32767.0
        vmovk   zmm25, -32767.0
        vpbroadcastd zmm24, [kffff]
        xor     ebx, ebx
.h:     mov     eax, [r11]
        lea     rsi, [rbp+rax*4]
        vmovdqa32 zmm0, [r13+rbx]
%assign k 0
%rep 4
        vpermps zmm1, zmm0, [rsi]                       ; h, open
        vpermps zmm2, zmm0, [rsi+TMPR]                  ; h_y
        vpermps zmm3, zmm0, [rsi+TMPR*2]
        vpermps zmm4, zmm0, [rsi+TMPR*3]
%if k==0
        vmulps  zmm16, zmm1, [r12]
        vmulps  zmm17, zmm1, [r12+256]
        vmulps  zmm18, zmm2, [r12]
        vmulps  zmm19, zmm3, [r12]
        vmulps  zmm20, zmm3, [r12+256]
        vmulps  zmm21, zmm4, [r12]
%else
        vfmadd231ps zmm16, zmm1, [r12+k*64]
        vfmadd231ps zmm17, zmm1, [r12+k*64+256]
        vfmadd231ps zmm18, zmm2, [r12+k*64]
        vfmadd231ps zmm19, zmm3, [r12+k*64]
        vfmadd231ps zmm20, zmm3, [r12+k*64+256]
        vfmadd231ps zmm21, zmm4, [r12+k*64]
%endif
%if k<3
        vpaddd  zmm0, zmm0, zmm27
%endif
%assign k k+1
%endrep
        vaddps  zmm16, zmm16, zmm19
        vmulps  zmm16, zmm16, [rt_half]{1to16}
        vmovups [r10+rbx], zmm16
%macro PKS 3                                            ; gx, gy, dst
        vmulps  %1, %1, zmm30
        vmulps  %2, %2, zmm29
        vmaxps  %1, %1, zmm25
        vminps  %1, %1, zmm26
        vmaxps  %2, %2, zmm25
        vminps  %2, %2, zmm26
        vcvtps2dq %1, %1
        vcvtps2dq %2, %2
        vpslld  %2, %2, 16
        vpandd  %1, %1, zmm24
        vpord   %1, %1, %2
        vmovdqu32 [%3+rbx], %1
%endmacro
        PKS     zmm17, zmm18, r8
        PKS     zmm20, zmm21, r9
        add     r11, 4
        add     r12, 512
        add     rbx, 64
        cmp     rbx, GW*4
        jb      .h
        add     rsp, 72
        pop     rdi
        ret
        section .rodata
        align 4
kffff:  dd 0xffff
        section .text
; ---- photons. Each node of the window sends one packet down; energy = projected area * transmission.
%macro UNPKS 3                                          ; packed -> gx, gy
        vpslld  %2, %1, 16
        vpsrad  %2, %2, 16
        vpsrad  %3, %1, 16
        vcvtdq2ps %2, %2
        vcvtdq2ps %3, %3
        vmulk   %2, %2, 3.0518509475997192e-5
        vmulk   %3, %3, 3.0518509475997192e-5
%endmacro
%macro QW 5                                             ; f -> w-, w0, w+  (quadratic B-spline), tmp
        vmovk   %5, 1.0
        vsubps  %5, %5, %1
        vmulps  %2, %5, %5
        vmulk   %2, %2, 0.5
        vmulps  %4, %1, %1
        vmulk   %4, %4, 0.5
        vmovk   %3, 1.0
        vsubps  %3, %3, %2
        vsubps  %3, %3, %4
%endmacro
%define CHR0 0.00525
%define CHR2 -0.00525
phot_row:
        push    rbp
        mov     rbp, rsp
        sub     rsp, 2048
        and     rsp, -64
        imul    rax, rsi, GW*GH*4*3
        mov     r15, [pAcc]
        add     r15, rax
        mov     r12, rdi
        imul    rax, rdi, GW*4
        mov     r13, [pS0]
        add     r13, rax
        mov     r14, [pS1]
        add     r14, rax
        ; which shutter time: a checkerboard of the two
        mov     eax, 0x5555
        test    edi, 1
        jz      .ev
        mov     eax, 0xaaaa
.ev:    kmovw   k2, eax
        vmovss  xmm0, [sww]
        vmulss  xmm0, xmm0, [kgwi]
        vbroadcastss zmm31, xmm0                        ; node spacing
        vcvtsi2ss xmm1, xmm1, edi
        vaddss  xmm1, xmm1, [rt_half]
        vfmadd213ss xmm1, xmm0, [swy]
        vbroadcastss zmm30, xmm1                        ; world y
        vmovss  xmm2, [fww]
        vmulss  xmm2, xmm2, [kgwi]
        vmovss  xmm3, [rt_one]
        vdivss  xmm3, xmm3, xmm2
        vbroadcastss zmm29, xmm3                        ; floor texels per metre
        vdivss  xmm0, xmm0, xmm2
        vmulss  xmm0, xmm0, xmm0
        vbroadcastss zmm28, xmm0                        ; energy of a node in floor texels
        vbroadcastss zmm27, [sunv]
        vbroadcastss zmm26, [sunv+4]
        vbroadcastss zmm25, [sunv+8]                    ; negative
        xor     ebx, ebx
.x:     vmovdqu32 zmm0, [r13+rbx*4]
        vmovdqu32 zmm0{k2}, [r14+rbx*4]
        UNPKS   zmm0, zmm1, zmm2
        vmovaps [rsp+1024], zmm1
        vmovaps [rsp+1088], zmm2
        ; n = (-gx,-gy,1)/len ; cosi = (s.gx + s.gy - sz)/len
        vmulps  zmm3, zmm1, zmm1
        vfmadd231ps zmm3, zmm2, zmm2
        vaddk   zmm3, zmm3, 1.0
        vrsqrt14ps zmm4, zmm3                           ; 1/len
        vmulps  zmm5, zmm27, zmm1
        vfmadd231ps zmm5, zmm26, zmm2
        vsubps  zmm5, zmm5, zmm25                       ; cosi*len
        vmaxk   zmm5, zmm5, 0.02
        vmulps  zmm6, zmm5, zmm4                        ; cosi
        ; t = e s + (e cosi - sqrt(1 - e^2 (1-cosi^2))) n
        vmovk   zmm7, 0.4372906
        vfnmadd231ps zmm7, zmm6, zmm6
        vaddk   zmm7, zmm7, 0.5627094                   ; 1 - cosi^2
        vmulk   zmm7, zmm7, -0.5627094
        vaddk   zmm7, zmm7, 1.0
        vsqrtps zmm7, zmm7
        vmulk   zmm8, zmm6, 0.7501397
        vsubps  zmm8, zmm8, zmm7
        vmulps  zmm8, zmm8, zmm4                        ; * 1/len
        vmulk   zmm9, zmm27, 0.7501397
        vfnmadd231ps zmm9, zmm8, zmm1
        vmulk   zmm10, zmm26, 0.7501397
        vfnmadd231ps zmm10, zmm8, zmm2
        vmulk   zmm11, zmm25, 0.7501397
        vaddps  zmm11, zmm11, zmm8                      ; tz < 0
        vmovk   zmm12, -0.25
        vdivps  zmm12, zmm12, zmm11
        BCI     zmm13, ebx
        vcvtdq2ps zmm13, zmm13
        vaddk   zmm13, zmm13, 0.5
        vfmadd213ps zmm13, zmm31, [swx]{1to16}          ; world x
        vmovaps [rsp+1152], zmm13
        vfmadd231ps zmm13, zmm9, zmm12
        vmovaps zmm14, zmm30
        vfmadd231ps zmm14, zmm10, zmm12
        ; energy
        vmovk   zmm15, 1.0
        vsubps  zmm15, zmm15, zmm6
        vmulps  zmm0, zmm15, zmm15
        vmulps  zmm0, zmm0, zmm0
        vmulps  zmm0, zmm0, zmm15
        vmovk   zmm15, 0.98
        vma231k zmm15, zmm0, -0.98
        vmulps  zmm15, zmm15, zmm5
        vdivps  zmm15, zmm15, zmm25
        vneg    zmm15, zmm15
        vmulps  zmm15, zmm15, zmm28
        ; sun between leaves: a soft moving pattern of light pools
        vmovaps [rsp+1216], zmm13
        vmovaps [rsp+1280], zmm14
        vmovaps [rsp+1344], zmm15
        vmovaps zmm16, zmm13
        vmovaps zmm17, zmm14
        call    dapple
        vmulps  zmm15, zmm0, [rsp+1344]
        vmovaps [rsp+1344], zmm15
%assign c 0
%rep 3
        vmovaps zmm0, [rsp+1216]
        vmovaps zmm1, [rsp+1280]
        vmovaps zmm15, [rsp+1344]
%if c!=1
        vmovk   zmm2, CHR%[c]                   ; red bends less, blue more
        vfmadd231ps zmm0, zmm2, [rsp+1024]
        vfmadd231ps zmm1, zmm2, [rsp+1088]
%endif
        vsubps  zmm0, zmm0, [fwx]{1to16}
        vsubps  zmm1, zmm1, [fwy]{1to16}
        vmulps  zmm0, zmm0, zmm29                       ; texel coordinate: centre of texel i at i+.5
        vmulps  zmm1, zmm1, zmm29
        vcmpk   k1, zmm0, gt, 1.01
        vcmpk   k3, zmm1, gt, 1.01
        kandw   k1, k1, k3
        vcmpk   k3, zmm0, lt, 2045.99
        kandw   k1, k1, k3
        vcmpk   k3, zmm1, lt, 1149.99
        kandw   k1, k1, k3
        kmovw   ecx, k1
        test    ecx, ecx
        jz      .skip%[c]
        vfloor  zmm2, zmm0
        vfloor  zmm3, zmm1
        vsubps  zmm0, zmm0, zmm2                        ; 0..1
        vsubps  zmm1, zmm1, zmm3
        vcvtps2dq zmm2, zmm2
        vcvtps2dq zmm3, zmm3
        vpslld  zmm3, zmm3, 11
        vpaddd  zmm2, zmm2, zmm3
        vpaddk  zmm2, zmm2, -(GW+1)
        vmovdqa32 [rsp+960], zmm2
        QW      zmm0, zmm4, zmm5, zmm6, zmm7
        vpxord  zmm7, zmm7, zmm7
        vmulps  zmm4, zmm4, zmm15
        vmulps  zmm5, zmm5, zmm15
        vmulps  zmm6, zmm6, zmm15
        QW      zmm1, zmm8, zmm9, zmm10, zmm11
        vmovaps [rsp+768], zmm8
        vmovaps [rsp+832], zmm9
        vmovaps [rsp+896], zmm10
        ; transpose the x weights to one xmm per photon
        vunpcklps zmm0, zmm4, zmm5
        vunpckhps zmm1, zmm4, zmm5
        vunpcklps zmm2, zmm6, zmm7
        vunpckhps zmm3, zmm6, zmm7
        vunpcklpd zmm4, zmm0, zmm2                      ; photons 0 4 8 12
        vunpckhpd zmm5, zmm0, zmm2                      ; 1 5 9 13
        vunpcklpd zmm6, zmm1, zmm3
        vunpckhpd zmm7, zmm1, zmm3
        vmovaps [rsp], zmm4
        vmovaps [rsp+64], zmm5
        vmovaps [rsp+128], zmm6
        vmovaps [rsp+192], zmm7
        lea     r9, [r15+c*GW*GH*4]
%assign g 0
%rep 4
%assign l 0
%rep 4
%assign ph g+l*4
        test    ecx, 1<<ph
        jz      .n%[c]_%[ph]
        mov     eax, [rsp+960+ph*4]
        lea     rax, [r9+rax*4]
        vmovaps xmm0, [rsp+g*64+l*16]
        vmulps  xmm1, xmm0, [rsp+768+ph*4]{1to4}
        vmulps  xmm2, xmm0, [rsp+832+ph*4]{1to4}
        vmulps  xmm3, xmm0, [rsp+896+ph*4]{1to4}
        vaddps  xmm1, xmm1, [rax]
        vaddps  xmm2, xmm2, [rax+GW*4]
        vaddps  xmm3, xmm3, [rax+GW*8]
        vmovups [rax], xmm1
        vmovups [rax+GW*4], xmm2
        vmovups [rax+GW*8], xmm3
.n%[c]_%[ph]:
%assign l l+1
%endrep
%assign g g+1
%endrep
.skip%[c]:
%assign c c+1
%endrep
        add     ebx, 16
        cmp     ebx, GW
        jb      .x
        mov     rsp, rbp
        pop     rbp
        ret
; light pools: zmm16, zmm17 = floor x, y (metres) -> zmm0 multiplier. Clobbers zmm0-15.
dapple: LANE    zmm18, L_dapple
        vmulk   zmm0, zmm16, 1.45
        vmulk   zmm1, zmm17, 1.75
        vbroadcastss zmm2, [timev]
        vma231k zmm0, zmm2, 0.021
        vma231k zmm1, zmm2, 0.013
        vaddk   zmm0, zmm0, 3.7
        vaddk   zmm1, zmm1, 9.2
        call    n2
        vmovaps zmm19, zmm0
        vmulk   zmm0, zmm16, 4.6
        vma231k zmm0, zmm17, 1.1
        vmulk   zmm1, zmm17, 5.1
        vbroadcastss zmm2, [timev]
        vma231k zmm0, zmm2, 0.09
        call    n2
        vma231k zmm19, zmm0, 0.40
        vmulk   zmm0, zmm19, 1.7
        vaddk   zmm0, zmm0, 0.60
        vsat    zmm0
        vsmooth zmm0, zmm1
        vsubk   zmm0, zmm0, 1.0
        vmulps  zmm0, zmm0, zmm18
        vaddk   zmm0, zmm0, 1.0
        ret
; ---- gather the threads' maps, clear them, soften by the width of the sun, pack 11:11:10 (square roots)
sum_row:
        imul    r8, rdi, GW*4
        mov     r9d, [rt_nthreads]
        xor     r10d, r10d
.p:     mov     rax, [pAcc]
        add     rax, r8
        mov     rdx, [pSum]
        add     rdx, r8
        xor     ecx, ecx
        vpxord  zmm3, zmm3, zmm3
.x:     vmovaps zmm0, [rax+rcx]
        vmovaps [rax+rcx], zmm3
        cmp     r9d, 1
        je      .s
        mov     r11d, r9d
        lea     rsi, [rax+rcx]
.t:     add     rsi, GW*GH*4*3
        vaddps  zmm0, zmm0, [rsi]
        vmovaps [rsi], zmm3
        dec     r11d
        cmp     r11d, 1
        ja      .t
.s:     vmovaps [rdx+rcx], zmm0
        add     ecx, 64
        cmp     ecx, GW*4
        jb      .x
        add     r8, GW*GH*4
        inc     r10d
        cmp     r10d, 3
        jb      .p
        ret
pack_row:
        mov     r12, rdi
        LANESS  xmm0, L_soft
        vcvtss2si r13d, xmm0                            ; tap distance, texels
        mov     eax, r12d
        sub     eax, r13d
        xor     ecx, ecx
        test    eax, eax
        cmovs   eax, ecx
        lea     edx, [r12d+r13d]
        cmp     edx, GH-1
        jbe     .k
        mov     edx, GH-1
.k:     imul    r8, rax, GW*4
        imul    r9, r12, GW*4
        imul    r10, rdx, GW*4
        mov     rax, [pSum]
        add     r8, rax
        add     r9, rax
        add     r10, rax
        shl     r13, 2
        mov     r14, r13
        neg     r14
        imul    r11, r12, GW*4
        add     r11, [pCau]
        xor     ebx, ebx
.x:
%assign c 0
%rep 3
%assign co c*GW*GH*4
        vmovaps Z(4+c), [r9+rbx+co]
        vaddps  Z(4+c), Z(4+c), Z(4+c)
        vaddps  Z(4+c), Z(4+c), [r8+rbx+co]
        vaddps  Z(4+c), Z(4+c), [r10+rbx+co]
        vaddps  Z(4+c), Z(4+c), Z(4+c)
%assign s 13
%rep 2
        lea     rax, [rbx+RR(s)]
        vmovups zmm1, [r9+rax+co]
        vaddps  zmm1, zmm1, zmm1
        vaddps  zmm1, zmm1, [r8+rax+co]
        vaddps  zmm1, zmm1, [r10+rax+co]
        vaddps  Z(4+c), Z(4+c), zmm1
%assign s s+1
%endrep
        vmulk   Z(4+c), Z(4+c), 0.0625
        vsqrtps Z(4+c), Z(4+c)
%assign c c+1
%endrep
        PK111110 zmm4, zmm5, zmm6, CQ21, CQ10
        vmovdqa32 [r11+rbx], zmm4
        add     rbx, 64
        cmp     rbx, GW*4
        jb      .x
        ret
; ================================================================================ per drawn frame
%macro LCPY 2
        LANESS  xmm0, %2
        vmovss  [%1], xmm0
%endmacro
light_frame:
        LCPY    swx, L_swx
        LCPY    swy, L_swy
        LCPY    sww, L_sww
        LCPY    fwx, L_fwx
        LCPY    fwy, L_fwy
        LCPY    fww, L_fww
        LCPY    sunv, L_sdx
        LCPY    sunv+4, L_sdy
        LCPY    sunv+8, L_sdz
        PFOR    synth_x, N/16
        PFOR    synth_y, M/16
        call    win_setup
        PFOR    win_row, GH
        PFOR    phot_row, GH
        PFOR    sum_row, GH
        PFOR    pack_row, GH
        ret

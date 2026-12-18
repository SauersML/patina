; lens.inc - depth of field. The picture is halved (twice for wide blurs), each half-size pixel gathers a disc as wide as its
; own circle of confusion from neighbours whose light would reach it, and the full picture takes the disc where it is soft.
%define HW (W/2)
%define HH (H/2)
%define QW (W/4)
%define QH (H/4)
%define NTAP 48
%assign HWm1i HW-1
%assign HHm1i HH-1
%define HWm1 %[HWm1i].0
%define HHm1 %[HHm1i].0
        section .bss
        alignb 64
hP:     resd HW*HH*4                    ; r g b coc, planar
qP:     resd QW*QH*4
hO:     resd HW*HH*3
tapx:   resd NTAP
tapy:   resd NTAP
tapr:   resd NTAP
tapok:  resd 1
        section .text
; halve plane rdi/4 (0-2 colour, 3 coc) row range
dn1:    ; edi = row of the half picture
        mov     r12d, edi
        xor     ebp, ebp
        vmovaps zmm30, [rt_even]
        vmovaps zmm31, [rt_odd]
.p:     lea     rax, [fbR]
        imul    rcx, rbp, PIX*4
        add     rax, rcx
        cmp     ebp, 3
        jne     .c
        lea     rax, [cocb]
.c:     imul    rcx, r12, W*8
        add     rax, rcx
        lea     rdx, [hP]
        imul    rcx, rbp, HW*HH*4
        add     rdx, rcx
        imul    rcx, r12, HW*4
        add     rdx, rcx
        mov     ecx, HW/16
.x:     vmovups zmm0, [rax]
        vmovups zmm1, [rax+64]
        vaddps  zmm0, zmm0, [rax+W*4]
        vaddps  zmm1, zmm1, [rax+W*4+64]
        vmovaps zmm2, zmm0
        vpermt2ps zmm0, zmm30, zmm1
        vpermt2ps zmm2, zmm31, zmm1
        vaddps  zmm0, zmm0, zmm2
        vmulk   zmm0, zmm0, 0.25
        vmovups [rdx], zmm0
        add     rax, 128
        add     rdx, 64
        dec     ecx
        jnz     .x
        inc     ebp
        cmp     ebp, 4
        jb      .p
        ret
dn2:    mov     r12d, edi
        xor     ebp, ebp
        vmovaps zmm30, [rt_even]
        vmovaps zmm31, [rt_odd]
.p:     lea     rax, [hP]
        imul    rcx, rbp, HW*HH*4
        add     rax, rcx
        imul    rcx, r12, HW*8
        add     rax, rcx
        lea     rdx, [qP]
        imul    rcx, rbp, QW*QH*4
        add     rdx, rcx
        imul    rcx, r12, QW*4
        add     rdx, rcx
        mov     ecx, QW/16
.x:     vmovups zmm0, [rax]
        vmovups zmm1, [rax+64]
        vaddps  zmm0, zmm0, [rax+HW*4]
        vaddps  zmm1, zmm1, [rax+HW*4+64]
        vmovaps zmm2, zmm0
        vpermt2ps zmm0, zmm30, zmm1
        vpermt2ps zmm2, zmm31, zmm1
        vaddps  zmm0, zmm0, zmm2
        vmulk   zmm0, zmm0, 0.25
        vmovups [rdx], zmm0
        add     rax, 128
        add     rdx, 64
        dec     ecx
        jnz     .x
        inc     ebp
        cmp     ebp, 4
        jb      .p
        ret
gath:   ; edi = row of the half picture
        mov     r12d, edi
        imul    rbx, rdi, HW*4
        vcvtsi2ss xmm0, xmm0, edi
        vbroadcastss zmm31, xmm0
        xor     r13d, r13d
.x:     vpbroadcastd zmm0, r13d
        vpaddd  zmm0, zmm0, [rt_iotai]
        vcvtdq2ps zmm30, zmm0
        lea     rsi, [hP]
        lea     rax, [rsi+rbx]
        vmovups zmm29, [rax+r13*4+HW*HH*12]
        vmulk   zmm29, zmm29, 0.5               ; radius in half pixels
        vmaxk   zmm1, zmm29, 0.0
        vmovups zmm20, [rax+r13*4]
        vmovups zmm21, [rax+r13*4+HW*HH*4]
        vmovups zmm22, [rax+r13*4+HW*HH*8]
        vcmpk   k1, zmm29, gt, 0.3
        kortestw k1, k1
        jz      .st
        vmovaps zmm23, [ones]                   ; weights
        vmulk   zmm20, zmm20, 1.0
        vcmpk   k5, zmm29, gt, 6.0              ; these read the quarter picture
        lea     rdi, [qP]
        xor     ebp, ebp
.k:     vbroadcastss zmm28, [tapr+rbp*4]
        vmulps  zmm28, zmm28, zmm29             ; distance of this tap
        vmovaps zmm0, zmm30
        vbroadcastss zmm2, [tapx+rbp*4]
        vfmadd231ps zmm0, zmm2, zmm29
        vmovaps zmm1, zmm31
        vbroadcastss zmm2, [tapy+rbp*4]
        vfmadd231ps zmm1, zmm2, zmm29
        vmaxk   zmm0, zmm0, 0.0
        vmaxk   zmm1, zmm1, 0.0
        vmink   zmm0, zmm0, %[HWm1]
        vmink   zmm1, zmm1, %[HHm1]
        vcvtps2dq zmm2, zmm0
        vcvtps2dq zmm3, zmm1
        vpmulk  zmm4, zmm3, HW
        vpaddd  zmm4, zmm4, zmm2
        vpsrld  zmm5, zmm2, 1
        vpsrld  zmm6, zmm3, 1
        vpmulk  zmm6, zmm6, QW
        vpaddd  zmm5, zmm5, zmm6
        kandnw  k6, k5, k1                      ; near: half picture
        kandw   k7, k5, k1
%assign pl 0
%rep 4
%assign zp pl+24
        kmovw   k2, k6
        kmovw   k3, k7
        vpxord  zmm%[zp], zmm%[zp], zmm%[zp]
        vgatherdps zmm%[zp]{k2}, [rsi+zmm4*4+pl*HW*HH*4]
        vgatherdps zmm%[zp]{k3}, [rdi+zmm5*4+pl*QW*QH*4]
%assign pl pl+1
%endrep
        vmulk   zmm27, zmm27, 0.5
        vsubps  zmm27, zmm27, zmm28
        vaddk   zmm27, zmm27, 1.0
        vsat    zmm27                           ; does its light reach us?
        vfmadd231ps zmm20, zmm24, zmm27
        vfmadd231ps zmm21, zmm25, zmm27
        vfmadd231ps zmm22, zmm26, zmm27
        vaddps  zmm23, zmm23, zmm27
        inc     ebp
        cmp     ebp, NTAP
        jb      .k
        vmovaps zmm0, [ones]
        vdivps  zmm0, zmm0, zmm23
        vmulps  zmm20, zmm20, zmm0
        vmulps  zmm21, zmm21, zmm0
        vmulps  zmm22, zmm22, zmm0
.st:    lea     rax, [hO]
        add     rax, rbx
        vmovups [rax+r13*4], zmm20
        vmovups [rax+r13*4+HW*HH*4], zmm21
        vmovups [rax+r13*4+HW*HH*8], zmm22
        add     r13d, 16
        cmp     r13d, HW
        jb      .x
        ret
comp:   ; edi = full row
        mov     r12d, edi
        imul    rbx, rdi, W*4
        vcvtsi2ss xmm0, xmm0, edi
        vbroadcastss zmm31, xmm0
        vmulk   zmm31, zmm31, 0.5
        vsubk   zmm31, zmm31, 0.25
        xor     r13d, r13d
        mov     ecx, HW
        mov     edx, HH
.x:     lea     rax, [cocb]
        add     rax, rbx
        vmovups zmm29, [rax+r13*4]
        vsubk   zmm29, zmm29, 0.7
        vmulk   zmm29, zmm29, 0.8
        vsat    zmm29
        vcmpk   k1, zmm29, gt, 0.0
        kortestw k1, k1
        jz      .n
        vpbroadcastd zmm0, r13d
        vpaddd  zmm0, zmm0, [rt_iotai]
        vcvtdq2ps zmm30, zmm0
        vmulk   zmm30, zmm30, 0.5
        vsubk   zmm30, zmm30, 0.25
        lea     rbp, [fbR]
        add     rbp, rbx
%assign pl 0
%rep 3
        lea     rsi, [hO+pl*HW*HH*4]
        vmovaps zmm0, zmm30
        vmovaps zmm1, zmm31
        call    tex2d
        vmovups zmm8, [rbp+r13*4+pl*PIX*4]
        vsubps  zmm0, zmm0, zmm8
        vfmadd231ps zmm8, zmm0, zmm29
        vmovups [rbp+r13*4+pl*PIX*4], zmm8
%assign pl pl+1
%endrep
.n:     add     r13d, 16
        cmp     r13d, W
        jb      .x
        ret
lens:   cmp     dword [tapok], 0
        jne     .go
        mov     dword [tapok], 1
        xor     ebx, ebx                        ; a sunflower of taps
        lea     r12, [tapx]
.t:     vcvtsi2ss xmm8, xmm8, ebx
        vaddss  xmm9, xmm8, [rt_half]
        vdivss  xmm9, xmm9, [ntapf]
        vsqrtss xmm9, xmm9, xmm9
        vmovss  [r12+rbx*4+NTAP*8], xmm9
        vmulss  xmm0, xmm8, [golden]
        vbroadcastss zmm0, xmm0
        call    vsincos
        vmulss  xmm0, xmm0, xmm9
        vmulss  xmm1, xmm1, xmm9
        vmovss  [r12+rbx*4], xmm1
        vmovss  [r12+rbx*4+NTAP*4], xmm0
        inc     ebx
        cmp     ebx, NTAP
        jb      .t
.go:    PFOR    dn1, HH
        PFOR    dn2, QH
        PFOR    gath, HH
        PFOR    comp, H
        ret
        [section .rodata]
        align 4
ntapf:  dd 48.0
golden: dd 2.39996323
        __?SECT?__

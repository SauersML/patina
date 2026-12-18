; sky.inc - the sky above the pool, as a stereographic map: [tone | tree | broken cloud | overcast], lit every frame
%define QSKY 2.6
        section .rodata
        align 4
kenh:   dd -1023.5
kenr:   dd 0.0009765625
        section .text
%macro DIRMAP 1                                         ; row reg edi/r12d, col ebx -> zmm20,21 = u,v ; zmm22 = z, zmm23 = 2/(1+r2)
        vcvtsi2ss xmm0, xmm0, %1
        vaddss  xmm0, xmm0, [kenh]
        vmulss  xmm0, xmm0, [kenr]
        vbroadcastss zmm21, xmm0
        BCI     zmm20, ebx
        vcvtdq2ps zmm20, zmm20
        vaddps  zmm20, zmm20, [kenh]{1to16}
        vmulps  zmm20, zmm20, [kenr]{1to16}
        vmulps  zmm0, zmm20, zmm20
        vfmadd231ps zmm0, zmm21, zmm21
        vaddk   zmm1, zmm0, 1.0
        vmovk   zmm23, 2.0
        vdivps  zmm23, zmm23, zmm1
        vsubk   zmm22, zmm23, 1.0                       ; z = 2/(1+r2) - 1
%endmacro
sky_bake:
        FRAME   16
        mov     r12, rdi
        xor     ebx, ebx
.x:     DIRMAP  r12d
        vmulps  zmm24, zmm20, zmm23                     ; dir x, y
        vmulps  zmm25, zmm21, zmm23
        vmaxk   zmm26, zmm22, 0.0
        vaddk   zmm26, zmm26, 0.16
        vdivps  zmm27, zmm24, zmm26                     ; on the cloud deck
        vdivps  zmm28, zmm25, zmm26
        ; overcast: long soft folds
        vmulk   zmm0, zmm27, 0.55
        vmulk   zmm1, zmm28, 0.8
        mov     eax, 3
        call    f2
        vmovaps zmm29, zmm0
        vmulk   zmm0, zmm27, 0.9
        vma231k zmm0, zmm29, 1.6
        vmulk   zmm1, zmm28, 1.35
        vma231k zmm1, zmm29, 1.1
        vaddk   zmm0, zmm0, 7.0
        mov     eax, 6
        call    f2
        vmulk   zmm0, zmm0, 0.85
        vma231k zmm0, zmm29, 0.35
        vaddk   zmm0, zmm0, 0.5
        vsat    zmm0
        vmulk   zmm0, zmm0, 255.0
        vcvtps2dq zmm30, zmm0
        ; broken cloud
        vmulk   zmm0, zmm27, 0.62
        vma231k zmm0, zmm29, 0.7
        vaddk   zmm0, zmm0, 31.0
        vmulk   zmm1, zmm28, 1.0
        vaddk   zmm1, zmm1, 3.0
        mov     eax, 7
        call    f2
        vaddk   zmm0, zmm0, 0.02
        vmulk   zmm0, zmm0, 3.2
        vaddk   zmm0, zmm0, 0.42
        vsat    zmm0
        vmulk   zmm0, zmm0, 255.0
        vcvtps2dq zmm0, zmm0
        vpslld  zmm0, zmm0, 8
        vpord   zmm30, zmm30, zmm0
        ; a line of trees all round
        vmulps  zmm2, zmm24, zmm24
        vfmadd231ps zmm2, zmm25, zmm25
        vmaxk   zmm2, zmm2, 1.0e-6
        vrsqrt14ps zmm2, zmm2
        vmulps  zmm26, zmm24, zmm2                      ; azimuth as a unit vector
        vmulps  zmm27, zmm25, zmm2
        vmulk   zmm0, zmm26, 2.7
        vmulk   zmm1, zmm27, 2.7
        vaddk   zmm0, zmm0, 3.3
        mov     eax, 5
        call    f2
        vmulk   zmm28, zmm0, 0.17
        vaddk   zmm28, zmm28, 0.135                     ; height of the crowns
        vmulk   zmm0, zmm20, 46.0
        vmulk   zmm1, zmm21, 46.0
        mov     eax, 4
        call    f2
        vmovaps zmm31, zmm0                             ; leaves
        vma231k zmm28, zmm0, 0.055
        vsubps  zmm28, zmm28, zmm22
        vmulk   zmm28, zmm28, 55.0
        vaddk   zmm28, zmm28, 0.5
        vsat    zmm28
        ; gaps in the crowns
        vmulk   zmm0, zmm31, 7.0
        vaddk   zmm0, zmm0, 9.0
        vma231k zmm0, zmm22, -6.0
        vsat    zmm0
        vmulps  zmm28, zmm28, zmm0
        vmulk   zmm28, zmm28, 255.0
        vcvtps2dq zmm28, zmm28
        vpslld  zmm28, zmm28, 16
        vpord   zmm30, zmm30, zmm28
        vmulk   zmm0, zmm31, 0.5
        vaddk   zmm0, zmm0, 0.12
        vsat    zmm0
        vmulk   zmm0, zmm0, 255.0
        vcvtps2dq zmm0, zmm0
        vpslld  zmm0, zmm0, 24
        vpord   zmm30, zmm30, zmm0
        imul    rax, r12, EN*4
        add     rax, [pSky]
        vmovdqa32 [rax+rbx*4], zmm30
        add     ebx, 16
        cmp     ebx, EN
        jb      .x
        UNFRAME
        ret
; ---- the branch. Grown by a small rule with a small random generator, drawn leaf by leaf into the map (scalar).
        section .bss
        alignb 4
seed:   resd 1
        section .rodata
        align 4
kr31:   dd 4.656612873e-10
kbr:    ; u, v, angle, thickness, step, steps
        dd  0.98, 0.26, 2.80, 0.0125, 0.0140, 92.0
        dd -0.93, 0.50, 0.10, 0.0080, 0.0125, 58.0
        dd  0.36,-0.96, 1.85, 0.0140, 0.0145, 88.0
kp5:    dd 0.5
k025:   dd 0.22
k07:    dd 0.72
kpx:    dd 1024.0
k255f:  dd 255.0
kwid:   dd 0.62
kabs:   dd 0x7fffffff
        section .text
rnd:                                                    ; -> xmm15 in -1..1
        mov     eax, [seed]
        imul    eax, eax, 1103515245
        add     eax, 12345
        mov     [seed], eax
        mov     edx, eax
        shr     edx, 13
        xor     eax, edx
        imul    eax, eax, 0x5bd1e995
        vcvtsi2ss xmm15, xmm15, eax
        vmulss  xmm15, xmm15, [kr31]
        ret
; blob(xmm8 u, xmm9 v, xmm10 angle, xmm11 length, xmm12 aspect): a leaf shape (aspect 1) or a disc (aspect 0), max-blended
blob:   push    rbx
        push    r12
        push    r13
        push    r14
        push    r15
        sub     rsp, 32
        vmovaps xmm0, xmm10
        call    vsincos
        vmovss  [rsp], xmm1                             ; cos
        vmovss  [rsp+4], xmm0
        call    rnd
        vandps  xmm15, xmm15, [kabs]{1to4}
        vmulss  xmm15, xmm15, [k255f]
        vcvttss2si r15d, xmm15
        vucomiss xmm12, [rt_zero]
        jne     .tone
        mov     r15d, 38                                ; wood is one tone, leaves are many
.tone:  shl     r15d, 24
        vmovss  xmm13, [rt_one]
        vdivss  xmm13, xmm13, xmm11                     ; 1/len
        vmulss  xmm0, xmm11, [kpx]
        vcvtss2si r14d, xmm0
        add     r14d, 2                                 ; half box in texels
        vmulss  xmm0, xmm8, [kpx]
        vsubss  xmm0, xmm0, [kenh]
        vcvtss2si r12d, xmm0
        vmulss  xmm0, xmm9, [kpx]
        vsubss  xmm0, xmm0, [kenh]
        vcvtss2si r13d, xmm0
        mov     ecx, r13d
        sub     ecx, r14d
        add     r13d, r14d
.y:     cmp     ecx, EN
        jae     .ny
        mov     edx, r12d
        sub     edx, r14d
        lea     ebx, [r12d+r14d]
        mov     eax, ecx
        imul    rax, rax, EN*4
        add     rax, [pSky]
.x:     cmp     edx, EN
        jae     .nx
        vcvtsi2ss xmm0, xmm0, edx
        vaddss  xmm0, xmm0, [kenh]
        vmulss  xmm0, xmm0, [kenr]
        vsubss  xmm0, xmm0, xmm8
        vcvtsi2ss xmm1, xmm1, ecx
        vaddss  xmm1, xmm1, [kenh]
        vmulss  xmm1, xmm1, [kenr]
        vsubss  xmm1, xmm1, xmm9
        vmulss  xmm2, xmm0, [rsp]
        vfmadd231ss xmm2, xmm1, [rsp+4]                 ; along
        vmulss  xmm3, xmm1, [rsp]
        vfnmadd231ss xmm3, xmm0, [rsp+4]
        vandps  xmm3, xmm3, [kabs]{1to4}
        vucomiss xmm12, [rt_zero]
        je      .disc
        vmulss  xmm2, xmm2, xmm13
        vmulss  xmm3, xmm3, xmm13
        vxorps  xmm5, xmm5, xmm5
        vmaxss  xmm4, xmm2, xmm5
        vmovss  xmm6, [rt_one]
        vsubss  xmm6, xmm6, xmm4
        vmaxss  xmm6, xmm6, xmm5
        vsqrtss xmm4, xmm4, xmm4
        vmulss  xmm4, xmm4, xmm6
        vmulss  xmm4, xmm4, [kwid]
        vsubss  xmm4, xmm4, xmm3
        vmulss  xmm4, xmm4, xmm11
        jmp     .cov
.disc:  vmulss  xmm2, xmm2, xmm2
        vfmadd231ss xmm2, xmm3, xmm3
        vsqrtss xmm2, xmm2, xmm2
        vsubss  xmm4, xmm11, xmm2
.cov:   vmulss  xmm4, xmm4, [kpx]
        vaddss  xmm4, xmm4, [kp5]
        vxorps  xmm5, xmm5, xmm5
        vmaxss  xmm4, xmm4, xmm5
        vminss  xmm4, xmm4, [rt_one]
        vmulss  xmm4, xmm4, [k255f]
        vcvtss2si esi, xmm4
        test    esi, esi
        jz      .nx
        movzx   edi, byte [rax+rdx*4+2]
        cmp     esi, edi
        jbe     .t
        mov     [rax+rdx*4+2], sil
.t:     cmp     esi, 128
        jb      .nx
        mov     edi, [rax+rdx*4]
        and     edi, 0x00ffffff
        or      edi, r15d
        mov     [rax+rdx*4], edi
.nx:    inc     edx
        cmp     edx, ebx
        jle     .x
.ny:    inc     ecx
        cmp     ecx, r13d
        jle     .y
        add     rsp, 32
        pop     r15
        pop     r14
        pop     r13
        pop     r12
        pop     rbx
        ret
; walk: locals on the stack: x y ang thick step n   ; ebx = depth
        section .rodata
        align 4
kw:     dd 0.17, 0.25, 0.45, 0.55, 0.018, 0.030, 0.9, 0.30, 0.013
        section .text
walk:   push    r12
        push    r13
        sub     rsp, 40
        vmovss  [rsp], xmm8
        vmovss  [rsp+4], xmm9
        vmovss  [rsp+8], xmm10
        vmovss  [rsp+12], xmm11
        vmovss  [rsp+16], xmm12
        mov     r12d, ecx                               ; steps
        mov     r13d, ecx
.s:     ; bend
        call    rnd
        vmulss  xmm0, xmm15, [kw]
        vaddss  xmm0, xmm0, [rsp+8]
        vmovss  [rsp+8], xmm0
        call    vsincos
        vmulss  xmm1, xmm1, [rsp+16]
        vaddss  xmm8, xmm1, [rsp]
        vmulss  xmm0, xmm0, [rsp+16]
        vaddss  xmm9, xmm0, [rsp+4]
        vmovss  [rsp], xmm8
        vmovss  [rsp+4], xmm9
        ; wood: thinner toward the tip
        vcvtsi2ss xmm0, xmm0, r12d
        vcvtsi2ss xmm1, xmm1, r13d
        vdivss  xmm0, xmm0, xmm1
        vmaxss  xmm0, xmm0, [k025]
        vmulss  xmm11, xmm0, [rsp+12]
        vxorps  xmm12, xmm12, xmm12
        vmovss  xmm10, [rsp+8]
        vmovss  [rsp+24], xmm11
        call    blob
        ; and between the steps: wood has no gaps
        mov     dword [rsp+28], 3
.gap:   vcvtsi2ss xmm3, xmm3, dword [rsp+28]
        vmulss  xmm3, xmm3, [kq]
        vmovss  xmm0, [rsp+8]
        vmovss  [rsp+32], xmm3
        call    vsincos
        vmulss  xmm3, xmm3, [rt_zero]
        vmovss  xmm3, [rsp+32]
        vmulss  xmm3, xmm3, [rsp+16]
        vmovss  xmm8, [rsp]
        vfnmadd231ss xmm8, xmm1, xmm3
        vmovss  xmm9, [rsp+4]
        vfnmadd231ss xmm9, xmm0, xmm3
        vmovss  xmm11, [rsp+24]
        vxorps  xmm12, xmm12, xmm12
        vmovss  xmm10, [rsp+8]
        call    blob
        dec     dword [rsp+28]
        jnz     .gap
        test    ebx, ebx
        jz      .leaves
        ; a twig now and then
        call    rnd
        vucomiss xmm15, [kw+8]
        jbe     .nx
        vmovss  xmm8, [rsp]
        vmovss  xmm9, [rsp+4]
        call    rnd
        vmovss  xmm10, [rsp+8]
        vmovss  xmm0, [kw+24]
        vandps  xmm1, xmm15, [kabs]{1to4}
        vaddss  xmm0, xmm0, xmm1
        vmulss  xmm0, xmm0, [k07]
        test    r12d, 1
        jz      .l
        vsubss  xmm10, xmm10, xmm0
        jmp     .w
.l:     vaddss  xmm10, xmm10, xmm0
.w:     vmovss  xmm11, [rsp+12]
        vmulss  xmm11, xmm11, [kp5]
        vmovss  xmm12, [rsp+16]
        vmulss  xmm12, xmm12, [k07]
        mov     ecx, r12d
        shr     ecx, 1
        add     ecx, 7
        cmp     ecx, 26
        jbe     .c
        mov     ecx, 26
.c:     dec     ebx
        call    walk
        inc     ebx
        jmp     .nx
.leaves: call   rnd
        vucomiss xmm15, [rt_zero]
        jb      .nx
        vmovss  xmm8, [rsp]
        vmovss  xmm9, [rsp+4]
        call    rnd
        vmulss  xmm10, xmm15, [kw+24]
        vaddss  xmm10, xmm10, [rsp+8]
        call    rnd
        vmulss  xmm11, xmm15, [kw+32]
        vaddss  xmm11, xmm11, [kw+20]
        vmovss  xmm12, [rt_one]
        call    blob
.nx:    dec     r12d
        jnz     .s
        add     rsp, 40
        pop     r13
        pop     r12
        ret
branch_bake:
        push    rbx
        push    r14
        sub     rsp, 8
        mov     dword [seed], 77123
        xor     r14d, r14d
.b:     imul    eax, r14d, 24
        lea     rdx, [kbr]
        add     rdx, rax
        vmovss  xmm8, [rdx]
        vmovss  xmm9, [rdx+4]
        vmovss  xmm10, [rdx+8]
        vmovss  xmm11, [rdx+12]
        vmovss  xmm12, [rdx+16]
        vcvtss2si ecx, [rdx+20]
        mov     ebx, 2
        call    walk
        inc     r14d
        cmp     r14d, 3
        jb      .b
        add     rsp, 8
        pop     r14
        pop     rbx
        ret
; ---- light the sky for this frame
%macro CMIX 4                                           ; zmm %1..%1+2 += w(zmm%2) * literal colour ... (r,g,b in %3 as list) unused
%endmacro
env_row:
        FRAME   8
        mov     r12, rdi
        imul    r13, rdi, EN*4
        mov     r14, r13
        add     r13, [pSky]
        add     r14, [pEnv]
        LANESS  xmm0, L_drift                           ; texels
        vcvttss2si r15d, xmm0
        vcvtsi2ss xmm1, xmm1, r15d
        vsubss  xmm0, xmm0, xmm1
        vbroadcastss zmm31, xmm0
        LANE    zmm30, L_storm
        LANE    zmm29, L_gold
        LANE    zmm28, L_skyg
        vbroadcastss zmm27, [glow]
        vbroadcastss zmm26, [glow+4]
        vbroadcastss zmm25, [glow+8]
        xor     ebx, ebx
.x:     DIRMAP  r12d
        ; clouds drift
        lea     eax, [ebx+r15d]
        and     eax, EN-1
        cmp     eax, EN-17
        jbe     .in
        mov     eax, EN-17
.in:    vmovdqu32 zmm0, [r13+rax*4]
        vmovdqu32 zmm1, [r13+rax*4+4]
        vpandk  zmm2, zmm0, 0xff
        vpandk  zmm3, zmm1, 0xff
        vpsrld  zmm0, zmm0, 8
        vpsrld  zmm1, zmm1, 8
        vpandk  zmm0, zmm0, 0xff
        vpandk  zmm1, zmm1, 0xff
        vcvtdq2ps zmm2, zmm2
        vcvtdq2ps zmm3, zmm3
        vcvtdq2ps zmm0, zmm0
        vcvtdq2ps zmm1, zmm1
        vmix    zmm2, zmm3, zmm31
        vmix    zmm0, zmm1, zmm31
        vmulk   zmm2, zmm2, 0.0039215686                ; A overcast
        vmulk   zmm3, zmm0, 0.0039215686                ; B broken
        vmaxk   zmm4, zmm22, 0.0
        vmovk   zmm5, 1.0
        vsubps  zmm5, zmm5, zmm4                        ; h = 1 - z
        ; --- overcast
        vmulps  zmm6, zmm2, zmm2
        vmulk   zmm6, zmm6, 0.95
        vaddk   zmm6, zmm6, 0.22
        vmulk   zmm7, zmm5, 0.35
        vaddk   zmm7, zmm7, 0.80
        vmulps  zmm6, zmm6, zmm7
        vmulk   zmm8, zmm6, 0.88
        vmulk   zmm9, zmm6, 0.97
        vmulk   zmm10, zmm6, 1.08
        vmulps  zmm7, zmm5, zmm5
        vmulps  zmm7, zmm7, zmm7
        vmulps  zmm7, zmm7, zmm5
        vmulps  zmm7, zmm7, zmm5                        ; h^6
        LANE    zmm11, L_seam
        vmulps  zmm7, zmm7, zmm11
        vma231k zmm8, zmm7, 0.80
        vma231k zmm9, zmm7, 0.42
        vma231k zmm10, zmm7, 0.05
        ; --- storm
        vmulps  zmm6, zmm2, zmm2
        vmulk   zmm6, zmm6, 0.26
        vaddk   zmm6, zmm6, 0.025
        vmulps  zmm7, zmm5, zmm5
        vmulps  zmm7, zmm7, zmm7
        vmulps  zmm7, zmm7, zmm7
        vmulk   zmm7, zmm7, 0.30
        vmulk   zmm11, zmm6, 0.78
        vma231k zmm11, zmm7, 0.92
        vmulk   zmm12, zmm6, 0.98
        vma231k zmm12, zmm7, 1.02
        vmulk   zmm13, zmm6, 1.16
        vma231k zmm13, zmm7, 0.95
        ; --- gold: toward the sun
        vmulps  zmm6, zmm20, zmm23
        vmulps  zmm6, zmm6, zmm27
        vmulps  zmm7, zmm21, zmm23
        vfmadd231ps zmm6, zmm7, zmm26
        vfmadd231ps zmm6, zmm22, zmm25                  ; cos to sun
        vmaxk   zmm6, zmm6, 0.0
        vmulps  zmm7, zmm6, zmm6
        vmulps  zmm14, zmm7, zmm7                       ; ^4
        vmulps  zmm15, zmm14, zmm14
        vmulps  zmm15, zmm15, zmm15                     ; ^16
        vmulps  zmm16, zmm15, zmm15
        vmulps  zmm16, zmm16, zmm16                     ; ^64
        vmulps  zmm17, zmm5, zmm5
        vmulps  zmm17, zmm17, zmm5                      ; h^3
        ; the storm has one tear in it, on the sun's side
        vmulps  zmm18, zmm2, zmm14
        vmulk   zmm18, zmm18, 2.4
        vma231k zmm11, zmm18, 0.90
        vma231k zmm12, zmm18, 0.98
        vma231k zmm13, zmm18, 1.04
        vmix    zmm8, zmm11, zmm30
        vmix    zmm9, zmm12, zmm30
        vmix    zmm10, zmm13, zmm30
        ; clear air
        vmulk   zmm11, zmm17, 1.55
        vma231k zmm11, zmm15, 1.1
        vma231k zmm11, zmm16, 3.0
        vaddk   zmm11, zmm11, 0.075
        vmulk   zmm12, zmm17, 0.90
        vma231k zmm12, zmm15, 0.58
        vma231k zmm12, zmm16, 1.7
        vaddk   zmm12, zmm12, 0.125
        vmulk   zmm13, zmm17, 0.13
        vma231k zmm13, zmm15, 0.16
        vma231k zmm13, zmm16, 0.6
        vaddk   zmm13, zmm13, 0.170
        ; cloud in it
        vmulk   zmm18, zmm14, 1.35
        vma231k zmm18, zmm16, 2.4
        vaddk   zmm18, zmm18, 0.62
        vsubps  zmm18, zmm18, zmm11
        vfmadd231ps zmm11, zmm18, zmm3
        vmulk   zmm18, zmm14, 0.66
        vma231k zmm18, zmm16, 1.2
        vaddk   zmm18, zmm18, 0.36
        vsubps  zmm18, zmm18, zmm12
        vfmadd231ps zmm12, zmm18, zmm3
        vmulk   zmm18, zmm14, 0.22
        vma231k zmm18, zmm16, 0.40
        vaddk   zmm18, zmm18, 0.10
        vsubps  zmm18, zmm18, zmm13
        vfmadd231ps zmm13, zmm18, zmm3
        vmix    zmm8, zmm11, zmm29
        vmix    zmm9, zmm12, zmm29
        vmix    zmm10, zmm13, zmm29
        ; --- trees
        vmovdqa32 zmm0, [r13+rbx*4]
        vpsrld  zmm1, zmm0, 24
        vcvtdq2ps zmm1, zmm1
        vmulk   zmm1, zmm1, 0.0039215686                ; tone
        vpsrld  zmm0, zmm0, 16
        vpandk  zmm0, zmm0, 0xff
        vcvtdq2ps zmm0, zmm0
        vmulk   zmm0, zmm0, 0.0039215686                ; cover
        vmulps  zmm2, zmm1, zmm29
        vaddk   zmm3, zmm14, 0.25
        vmulps  zmm2, zmm2, zmm3                        ; sun through a leaf
        vmovk   zmm3, 1.0
        vfnmadd231ps zmm3, zmm30, [k07]{1to16}
        vmulk   zmm4, zmm1, 0.055
        vaddk   zmm4, zmm4, 0.012
        vmulps  zmm4, zmm4, zmm3
        vmulk   zmm5, zmm4, 0.72
        vma231k zmm5, zmm2, 0.110
        vmulk   zmm6, zmm4, 1.18
        vma231k zmm6, zmm2, 0.045
        vmulk   zmm7, zmm4, 0.55
        vma231k zmm7, zmm2, 0.008
        vmix    zmm8, zmm5, zmm0
        vmix    zmm9, zmm6, zmm0
        vmix    zmm10, zmm7, zmm0
        vmulps  zmm8, zmm8, zmm28
        vmulps  zmm9, zmm9, zmm28
        vmulps  zmm10, zmm10, zmm28
        vsqrtps zmm8, zmm8
        vsqrtps zmm9, zmm9
        vsqrtps zmm10, zmm10
        PK111110 zmm8, zmm9, zmm10, EQ21, EQ10
        vmovdqa32 [r14+rbx*4], zmm8
        add     ebx, 16
        cmp     ebx, EN
        jb      .x
        UNFRAME
        ret
        section .bss
        alignb 4
glow:   resd 4                                          ; unit vector to the sun
        section .text

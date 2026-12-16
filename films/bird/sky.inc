; sky.inc - the painted part: afterglow, high cloud, the far shore with its bare trees, reeds, and floodwater that holds all of it.
%define SW      (W/2)
%define SH      (H/2)
%define LAW     16384                   ; the shore, painted once: azimuth -75..75 deg, elevation -0.3..4.4 deg
%define LAH     512
        section .bss
        alignb 64
skR:    resd SW*SH+64
skG:    resd SW*SH+64
skB:    resd SW*SH+64
land_p: resq 1                          ; two planes: near silhouettes, far woods
sty:    resd 2                          ; the star on the film: x, y
        section .text
%macro RAYS 0                           ; zmm20 zmm21 zmm22 = unit ray for film offsets zmm0 (x right) zmm1 (y up), px at 1920 / focal
        vbroadcastss zmm20, [cam+36]
        vbroadcastss zmm21, [cam+40]
        vbroadcastss zmm22, [cam+44]
        vfmadd231ps zmm20, zmm0, [cam+12]{1to16}
        vfmadd231ps zmm21, zmm0, [cam+16]{1to16}
        vfmadd231ps zmm22, zmm0, [cam+20]{1to16}
        vfmadd231ps zmm20, zmm1, [cam+24]{1to16}
        vfmadd231ps zmm21, zmm1, [cam+28]{1to16}
        vfmadd231ps zmm22, zmm1, [cam+32]{1to16}
        vmulps  zmm2, zmm20, zmm20
        vfmadd231ps zmm2, zmm21, zmm21
        vfmadd231ps zmm2, zmm22, zmm22
        vrsqrt14ps zmm2, zmm2
        vmulps  zmm20, zmm20, zmm2
        vmulps  zmm21, zmm21, zmm2
        vmulps  zmm22, zmm22, zmm2
%endmacro
; ---- one row of half-size sky; below the horizon it is the mirrored sky
sky_row:
        mov     r12, rdi
        mov     r15, [lane_ptr]
        imul    r13, rdi, SW*4
        vcvtsi2ss xmm0, xmm0, edi
        vaddss  xmm0, xmm0, xmm0
        vaddss  xmm0, xmm0, [rt_half]
        vaddss  xmm0, xmm0, [rt_half]
        vmovss  xmm1, [rt_h2]
        vsubss  xmm1, xmm1, xmm0
        vmulss  xmm2, xmm2, xmm2
        vmovss  xmm2, [cam+48]
        vmulss  xmm2, xmm2, [k_ksc]
        vdivss  xmm1, xmm1, xmm2
        vbroadcastss zmm19, xmm1                ; y / focal
        vmovss  xmm0, [rt_one]
        vdivss  xmm0, xmm0, xmm2
        vbroadcastss zmm18, xmm0                ; 1 / focal
        xor     ebp, ebp
.x:     vpbroadcastd zmm0, ebp
        vpaddd  zmm0, zmm0, [rt_iotai]
        vcvtdq2ps zmm0, zmm0
        vaddps  zmm0, zmm0, zmm0
        vaddk   zmm0, zmm0, 1.0
        vsubps  zmm0, zmm0, [rt_w2]{1to16}
        vmulps  zmm0, zmm0, zmm18
        vmovaps zmm1, zmm19
        RAYS
        vabs    zmm21, zmm21                    ; el
        vmulps  zmm0, zmm20, zmm20
        vfmadd231ps zmm0, zmm22, zmm22
        vrsqrt14ps zmm0, zmm0
        vmulps  zmm23, zmm20, zmm0              ; sin az, cos az (the sun went down at az = SUNAZ)
        vmulps  zmm24, zmm22, zmm0
        VB      zmm1, L_sunS
        VB      zmm2, L_sunC
        vmulps  zmm17, zmm24, zmm2
        vfmadd231ps zmm17, zmm23, zmm1          ; cos of the angle from the glow
        vsubk   zmm0, zmm17, 1.0
        vmulk   zmm0, zmm0, 5.0
        call    vexp
        vmovaps zmm16, zmm0                     ; glow by azimuth
        ; ---- high cloud: long fibres on a plane far above, combed one way, torn by a slow field
        vaddk   zmm0, zmm21, 0.075
        vmovk   zmm1, 1.0
        vdivps  zmm25, zmm1, zmm0
        vmulps  zmm26, zmm20, zmm25
        vmulps  zmm27, zmm22, zmm25
        vbroadcastss zmm0, [timev]
        vmulk   zmm0, zmm0, 0.0035
        vaddps  zmm26, zmm26, zmm0
        vmulk   zmm0, zmm26, 0.42
        vmulk   zmm1, zmm27, 0.42
        vaddk   zmm1, zmm1, 3.7
        mov     eax, 4
        call    f2
        vmovaps zmm28, zmm0                     ; big patches and warp
        vmulk   zmm0, zmm26, 0.80               ; fibres: across 1, along 0.16
        vma231k zmm0, zmm27, 0.62
        vmulk   zmm1, zmm26, -0.62
        vma231k zmm1, zmm27, 0.80
        vmulk   zmm0, zmm0, 0.30
        vmulk   zmm1, zmm1, 2.1
        vma231k zmm0, zmm28, 1.3
        vma231k zmm1, zmm28, 2.6
        mov     eax, 6
        call    f2
        vmovaps zmm29, zmm0
        vmulk   zmm0, zmm28, 1.5
        vma231k zmm0, zmm29, 1.15
        VB      zmm1, L_cloud
        vaddps  zmm0, zmm0, zmm1
        vmulk   zmm0, zmm0, 1.7
        vsat    zmm0
        vsmooth zmm0, zmm1
        vmulk   zmm1, zmm21, 9.0                ; they thin into the haze low down
        vmink   zmm1, zmm1, 1.0
        vmulps  zmm30, zmm0, zmm1               ; cirrus 0..1
        ; ---- low bars of cloud in front of the ember
        vmovaps zmm0, zmm23
        vmovaps zmm1, zmm24
        call    vatan2
        vmovaps zmm31, zmm0                     ; azimuth
        vmulk   zmm0, zmm31, 2.6
        vma231k zmm0, zmm21, 6.0
        vmulk   zmm1, zmm21, 34.0
        vma231k zmm1, zmm31, 1.4
        vaddk   zmm1, zmm1, 11.3
        mov     eax, 5
        call    f2
        VB      zmm1, L_bars
        vaddps  zmm0, zmm0, zmm1
        vmulk   zmm0, zmm0, 3.4
        vsat    zmm0
        vsmooth zmm0, zmm1
        vmovaps zmm29, zmm0
        vmulk   zmm1, zmm21, -13.0
        vmovaps zmm0, zmm1
        call    vexp
        vmulps  zmm29, zmm29, zmm0
        vmulk   zmm0, zmm21, 60.0
        vsat    zmm0
        vmulps  zmm29, zmm29, zmm0
        ; ---- the light: exponentials in height, each its own colour
%macro EXH 2
        vmulk   zmm0, zmm21, %2
        call    vexp
        vmovaps %1, zmm0
%endmacro
        EXH     zmm8, -2.6
        EXH     zmm9, -7.4
        EXH     zmm10, -17.0
        EXH     zmm11, -42.0
        vmulk   zmm0, zmm16, 0.68
        vaddk   zmm0, zmm0, 0.32
        vmulps  zmm9, zmm9, zmm0
        vmulk   zmm0, zmm16, 0.90
        vaddk   zmm0, zmm0, 0.10
        vmulps  zmm10, zmm10, zmm0
        vmulps  zmm11, zmm11, zmm16
        vmulps  zmm11, zmm11, zmm16
        ; how lit the cloud is: from below, warm near the glow, slate above
        vmulk   zmm12, zmm9, 1.0
        vmulk   zmm0, zmm29, 0.62
        vmovk   zmm13, 1.0
        vsubps  zmm13, zmm13, zmm0              ; what the bars let through
%assign c 0
%rep 3
        VB      zmm0, L_cZ0+c
        VB      zmm1, L_cS0+c
        vfmadd231ps zmm0, zmm8, zmm1
        VB      zmm1, L_cR0+c
        vfmadd231ps zmm0, zmm9, zmm1
        VB      zmm1, L_cE0+c
        vmulps  zmm2, zmm10, zmm1
        VB      zmm1, L_cG0+c
        vfmadd231ps zmm2, zmm11, zmm1
        vfmadd231ps zmm0, zmm2, zmm13
        ; cirrus: adds the glow it catches, takes a little of what is behind
        VB      zmm1, L_cC0+c
        vmulps  zmm1, zmm1, zmm12
        VB      zmm2, L_cV0+c
        vfmadd231ps zmm1, zmm8, zmm2
        vmulk   zmm2, zmm30, 0.30
        vfnmadd231ps zmm0, zmm0, zmm2
        vfmadd231ps zmm0, zmm1, zmm30
        ; the bars are slate with a warm edge
        VB      zmm1, L_cB0+c
        vsubps  zmm1, zmm1, zmm0
        vmulk   zmm2, zmm29, 0.45
        vfmadd231ps zmm0, zmm1, zmm2
        lea     rax, [skR+c*(SW*SH+64)*4]
        add     rax, r13
        vmovups [rax+rbp*4], zmm0
%assign c c+1
%endrep
        add     ebp, 16
        cmp     ebp, SW
        jb      .x
        ret
; ================================================================================ the shore, painted once
; a tapered stroke into a plane: xmm0,1 -> xmm2,3 (texels), half widths xmm4 -> xmm5 ; rdi = plane. coverage = max
stroke:
        push    rbx
        push    rbp
        push    r12
        push    r13
        vsubss  xmm6, xmm2, xmm0
        vsubss  xmm7, xmm3, xmm1
        vmulss  xmm8, xmm6, xmm6
        vfmadd231ss xmm8, xmm7, xmm7
        vaddss  xmm8, xmm8, [k_eps]
        vmovss  xmm9, [rt_one]
        vdivss  xmm8, xmm9, xmm8
        vmaxss  xmm10, xmm4, xmm5
        vaddss  xmm10, xmm10, xmm9
        vminss  xmm11, xmm0, xmm2
        vsubss  xmm11, xmm11, xmm10
        vcvtss2si esi, xmm11
        vmaxss  xmm11, xmm0, xmm2
        vaddss  xmm11, xmm11, xmm10
        vcvtss2si ebp, xmm11
        vminss  xmm11, xmm1, xmm3
        vsubss  xmm11, xmm11, xmm10
        vcvtss2si ecx, xmm11
        vmaxss  xmm11, xmm1, xmm3
        vaddss  xmm11, xmm11, xmm10
        vcvtss2si edx, xmm11
        test    esi, esi
        js      .out
        cmp     ebp, LAW-20
        jg      .out
        cmp     ecx, 0
        jge     .a
        xor     ecx, ecx
.a:     cmp     edx, LAH-1
        jle     .b
        mov     edx, LAH-1
.b:     vbroadcastss zmm16, xmm0
        vbroadcastss zmm17, xmm1
        vbroadcastss zmm18, xmm6
        vbroadcastss zmm19, xmm7
        vbroadcastss zmm20, xmm8
        vbroadcastss zmm21, xmm4
        vsubss  xmm5, xmm5, xmm4
        vbroadcastss zmm22, xmm5
        jmp     .yc
.y:     imul    rax, rcx, LAW*4
        add     rax, rdi
        vcvtsi2ss xmm1, xmm1, ecx
        vbroadcastss zmm1, xmm1
        vsubps  zmm1, zmm1, zmm17
        mov     ebx, esi
.x:     vpbroadcastd zmm0, ebx
        vpaddd  zmm0, zmm0, [rt_iotai]
        vcvtdq2ps zmm0, zmm0
        vsubps  zmm0, zmm0, zmm16
        vmulps  zmm2, zmm0, zmm18
        vfmadd231ps zmm2, zmm1, zmm19
        vmulps  zmm2, zmm2, zmm20
        vsat    zmm2
        vfnmadd231ps zmm0, zmm2, zmm18
        vmovaps zmm3, zmm1
        vfnmadd231ps zmm3, zmm2, zmm19
        vmulps  zmm0, zmm0, zmm0
        vfmadd231ps zmm0, zmm3, zmm3
        vsqrtps zmm0, zmm0
        vmovaps zmm4, zmm21
        vfmadd231ps zmm4, zmm2, zmm22           ; half width here
        vsubps  zmm3, zmm4, zmm0
        vaddk   zmm3, zmm3, 0.5
        vsat    zmm3
        vaddps  zmm4, zmm4, zmm4
        vmink   zmm4, zmm4, 1.0
        vmulps  zmm3, zmm3, zmm4                ; thinner than a texel: fainter
        vmaxps  zmm3, zmm3, [rax+rbx*4]
        vmovups [rax+rbx*4], zmm3
        add     ebx, 16
        cmp     ebx, ebp
        jle     .x
        inc     ecx
.yc:    cmp     ecx, edx
        jle     .y
.out:   pop     r13
        pop     r12
        pop     rbp
        pop     rbx
        ret
rnd:                                            ; xmm15 = uniform 0..1 ; state r15d. clobbers eax
        imul    r15d, r15d, 1664525
        add     r15d, 1013904223
        mov     eax, r15d
        shr     eax, 9
        or      eax, 0x3f800000
        vmovd   xmm15, eax
        vsubss  xmm15, xmm15, [rt_one]
        ret
; tree(xmm0 x, xmm1 y, xmm2 angle from up, xmm3 length, xmm4 half width, ebp levels) grows by itself
tree:
        sub     rsp, 56
        vmovss  [rsp], xmm0
        vmovss  [rsp+4], xmm1
        vmovss  [rsp+8], xmm2
        vmovss  [rsp+12], xmm3
        vmovss  [rsp+16], xmm4
        mov     dword [rsp+20], 3               ; three joints a branch
.seg:   call    rnd                             ; wander, and lean back to the light
        vsubss  xmm0, xmm15, [rt_half]
        vmulss  xmm0, xmm0, [t_wan]
        vmovss  xmm2, [rsp+8]
        vaddss  xmm2, xmm2, xmm0
        vmulss  xmm2, xmm2, [t_trop]
        vmovss  [rsp+8], xmm2
        vbroadcastss zmm0, xmm2
        call    vsincos
        vmulss  xmm3, xmm0, [rsp+12]
        vmulss  xmm3, xmm3, [t_3rd]
        vmulss  xmm5, xmm1, [rsp+12]
        vmulss  xmm5, xmm5, [t_3rd]
        vmovss  xmm0, [rsp]
        vmovss  xmm1, [rsp+4]
        vaddss  xmm2, xmm0, xmm3
        vaddss  xmm3, xmm1, xmm5
        vmovss  [rsp+24], xmm2
        vmovss  [rsp+28], xmm3
        vmovss  xmm4, [rsp+16]
        vmulss  xmm5, xmm4, [t_tap]
        vmovss  [rsp+16], xmm5
        call    stroke
        vmovss  xmm0, [rsp+24]
        vmovss  [rsp], xmm0
        vmovss  xmm0, [rsp+28]
        vmovss  [rsp+4], xmm0
        test    ebp, ebp
        jz      .nx
        ; a side shoot from each joint
        cmp     dword [rsp+20], 3
        je      .nx
        call    .shoot
.nx:    dec     dword [rsp+20]
        jnz     .seg
        test    ebp, ebp
        jz      .e
        call    .shoot
        call    .shoot
.e:     add     rsp, 56
        ret
.shoot: ; (one return address deeper)
        call    rnd
        vaddss  xmm1, xmm15, [t_sp0]
        vmulss  xmm1, xmm1, [t_spr]
        xor     dword [rsp+8+32], 1             ; left, right, left
        test    dword [rsp+8+32], 1
        jz      .r
        vxorps  xmm2, xmm2, xmm2
        vsubss  xmm1, xmm2, xmm1
.r:     vaddss  xmm2, xmm1, [rsp+8+8]
        call    rnd
        vmulss  xmm3, xmm15, [t_l1]
        vaddss  xmm3, xmm3, [t_l0]
        vmulss  xmm3, xmm3, [rsp+8+12]
        vmovss  xmm4, [rsp+8+16]
        vmulss  xmm4, xmm4, [t_w]
        vmovss  xmm0, [rsp+8+0]
        vmovss  xmm1, [rsp+8+4]
        dec     ebp
        call    tree
        inc     ebp
        ret
; scatter of trees: rdi plane, r12d count, tables in t_*: a wood along the horizon
land_init:
        mov     rdi, LAW*LAH*2*4+65536
        call    rt_alloc
        mov     [land_p], rax
        PFOR    land_job, 2
        ret
land_job:                                       ; edi = 0 near, 1 far
        mov     r14d, edi
        imul    rax, rdi, LAW*LAH*4
        add     rax, [land_p]
        mov     rdi, rax
        mov     r15d, 90210
        test    r14d, r14d
        jnz     .far
        mov     r12d, 150
        mov     r15d, 4711
        jmp     .t
.far:   mov     r12d, 900
.t:     ; where: clumped by noise, thinner in front of the glow
        call    rnd
        vmulss  xmm10, xmm15, [t_law]
        vaddss  xmm10, xmm10, [t_40]
        vmovss  [rsp-8], xmm10
        vmulss  xmm0, xmm10, [t_clump]
        sub     rsp, 24
        vmovss  [rsp], xmm10
        vbroadcastss zmm0, xmm0
        vcvtsi2ss xmm1, xmm1, r14d
        vbroadcastss zmm1, xmm1
        vaddk   zmm1, zmm1, 7.7
        call    n2
        vmovss  [rsp+4], xmm0
        call    rnd
        vmulss  xmm1, xmm15, [t_p8]
        vsubss  xmm1, xmm1, [t_p25]
        vucomiss xmm1, [rsp+4]
        ja      .skip
        call    rnd
        vmulss  xmm3, xmm15, xmm15              ; height: mostly modest, a few kings
        test    r14d, r14d
        jnz     .fh
        vmulss  xmm3, xmm3, [t_h1]
        vaddss  xmm3, xmm3, [t_h0]
        mov     ebp, 6
        jmp     .go
.fh:    vmulss  xmm3, xmm3, [t_f1]
        vaddss  xmm3, xmm3, [t_f0]
        mov     ebp, 4
.go:    vmovss  xmm4, [t_wd]
        vmulss  xmm4, xmm4, xmm3
        call    rnd
        vsubss  xmm2, xmm15, [rt_half]
        vmulss  xmm2, xmm2, [t_lean]
        vmovss  xmm0, [rsp]
        vmovss  xmm1, [t_base]
        call    tree
.skip:  add     rsp, 24
        dec     r12d
        jnz     .t
        ; ---- the ground line: hedge and bank, ragged ; near plane also gets the reed bed
        mov     rsi, rdi
        xor     ebp, ebp
.g:     vpbroadcastd zmm0, ebp
        vpaddd  zmm0, zmm0, [rt_iotai]
        vcvtdq2ps zmm20, zmm0
        vmulk   zmm0, zmm20, 0.0035
        vcvtsi2ss xmm1, xmm1, r14d
        vbroadcastss zmm1, xmm1
        vaddk   zmm1, zmm1, 3.3
        mov     eax, 7
        call    f2
        vmovaps zmm21, zmm0
        vmulk   zmm0, zmm20, 0.09
        vmovk   zmm1, 9.1
        mov     eax, 3
        call    f2
        test    r14d, r14d
        jnz     .gf
        vmulk   zmm21, zmm21, 17.0
        vma231k zmm21, zmm0, 6.0
        vaddk   zmm21, zmm21, 40.0              ; near bank: horizon is row 33.5
        jmp     .gg
.gf:    vmulk   zmm21, zmm21, 26.0
        vma231k zmm21, zmm0, 9.0
        vaddk   zmm21, zmm21, 45.0
.gg:    xor     ecx, ecx
.gy:    vcvtsi2ss xmm1, xmm1, ecx
        vbroadcastss zmm1, xmm1
        vsubps  zmm2, zmm21, zmm1
        vmulk   zmm2, zmm2, 0.6
        vaddk   zmm2, zmm2, 0.5
        vsat    zmm2
        imul    rax, rcx, LAW*4
        add     rax, rsi
        vmaxps  zmm2, zmm2, [rax+rbp*4]
        vmovups [rax+rbp*4], zmm2
        inc     ecx
        cmp     ecx, 120
        jb      .gy
        add     ebp, 16
        cmp     ebp, LAW
        jb      .g
        test    r14d, r14d
        jnz     .done
        ; ---- the reed bed: a few thousand stems with bent plumes
        mov     r12d, 11000
        mov     r15d, 1234567
.reed:  call    rnd
        vmovaps xmm10, xmm15
        call    rnd
        vaddss  xmm10, xmm10, xmm15
        vsubss  xmm10, xmm10, [rt_one]          ; triangular about the roost
        vmulss  xmm10, xmm10, [r_wid]
        vaddss  xmm10, xmm10, [r_cen]
        call    rnd
        vmulss  xmm11, xmm15, xmm15
        vmulss  xmm11, xmm11, [r_h1]
        vaddss  xmm11, xmm11, [r_h0]
        sub     rsp, 24
        vmovss  [rsp+12], xmm10
        vmovss  [rsp+16], xmm11
        vmulss  xmm0, xmm10, [r_cl]
        vbroadcastss zmm0, xmm0
        vmovk   zmm1, 5.5
        mov     eax, 4
        call    f2
        vmulss  xmm0, xmm0, [r_ca]
        vaddss  xmm0, xmm0, [rt_one]
        vmovss  xmm11, [rsp+16]
        vmulss  xmm11, xmm11, xmm0
        vmovss  xmm10, [rsp+12]
        vmovss  [rsp], xmm10
        vmovss  [rsp+4], xmm11
        call    rnd
        vsubss  xmm12, xmm15, [t_p3]
        vmulss  xmm12, xmm12, [r_ln]
        vmovss  [rsp+8], xmm12
        vmovaps xmm0, xmm10
        vmovss  xmm1, [t_base]
        vaddss  xmm2, xmm10, xmm12
        vaddss  xmm3, xmm1, xmm11
        vmovss  xmm4, [r_w0]
        vmovss  xmm5, [r_w1]
        call    stroke
        vmovss  xmm0, [rsp]                     ; plume, blown over
        vaddss  xmm0, xmm0, [rsp+8]
        vmovss  xmm1, [t_base]
        vaddss  xmm1, xmm1, [rsp+4]
        vaddss  xmm2, xmm0, [r_px]
        vaddss  xmm2, xmm2, [rsp+8]
        vaddss  xmm3, xmm1, [r_py]
        vmovss  xmm4, [r_pw]
        vmovss  xmm5, [r_w1]
        call    stroke
        add     rsp, 24
        dec     r12d
        jnz     .reed
.done:  ret
        section .rodata
        align 4
t_wan:  dd 0.5
t_trop: dd 0.95
t_3rd:  dd 0.3333
t_tap:  dd 0.93
t_sp0:  dd 0.75
t_spr:  dd 0.46
t_l0:   dd 0.56
t_l1:   dd 0.24
t_w:    dd 0.6
t_law:  dd 16200.0
t_40:   dd 60.0
t_clump: dd 0.0021
t_p8:   dd 0.75
t_p25:  dd 0.36
t_h0:   dd 20.0
t_h1:   dd 74.0
t_f0:   dd 9.0
t_f1:   dd 24.0
t_wd:   dd 0.036
t_lean: dd 0.16
t_base: dd 30.0
t_p3:   dd 0.3
r_cl:   dd 0.011
r_ca:   dd 1.7
r_cen:  dd 8480.0
r_wid:  dd 2300.0
r_h0:   dd 9.0
r_h1:   dd 36.0
r_ln:   dd 9.0
r_w0:   dd 0.6
r_w1:   dd 0.36
r_px:   dd 2.6
r_py:   dd 5.0
r_pw:   dd 1.05
        section .text

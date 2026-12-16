; fall.inc - the others. Eight more crystals from the same rule: each hears the same weather in another order, so each is another
; shape. They drift out of focus behind the slide all through the film and at the end they are what the air is full of.
%define KF      8
%define TN      320                     ; texture side at level 0, then 160 80 40 20
%define TLV     (TN*TN+(TN/2)*(TN/2)+(TN/4)*(TN/4)+(TN/8)*(TN/8)+(TN/16)*(TN/16))
%define NFL     1280
        section .rodata
        align 4
; first frame of weather, frames of weather per frame of growth, how long, gain on the steps
kf_w:   dd 1480, 2.0, 1400, 1.0
        dd  300, 3.0, 1500, 1.6
        dd 1000, 2.0, 1500, 1.3
        dd 1900, 1.0, 1500, 1.0
        dd 1300, 1.0, 1500, 1.2
        dd  700, 4.0, 1500, 1.3
        dd 1700, 3.0, 1500, 1.4
        dd 1100, 1.0, 1500, 1.8
lv_n:   dd TN, TN/2, TN/4, TN/8, TN/16
lv_o:   dd 0, TN*TN, TN*TN+TN*TN/4, TN*TN+TN*TN/4+TN*TN/16, TN*TN+TN*TN/4+TN*TN/16+TN*TN/64
lv_s:   dd 1.0, 0.5, 0.25, 0.125, 0.0625
fl_nm:  db "/tmp/ice_ck/flakes", 0
        section .bss
        alignb 64
texH:   resd TLV*KF
texE:   resd TLV*KF
        alignb 64
fl_x:   resd NFL
fl_y:   resd NFL
fl_r:   resd NFL
fl_a:   resd NFL                        ; pixel -> lattice, 2x2
fl_b:   resd NFL
fl_c:   resd NFL
fl_d:   resd NFL
fl_l:   resd NFL                        ; level
fl_g:   resd NFL                        ; brightness
fl_z:   resd NFL
fl_e:   resd NFL                        ; half extent, px
fl_px:  resd NFL                        ; fraction of light let through (defocus spreads it)
fl_side: resd 1                         ; 0 = behind the main crystal, 1 = before it
        FV f_d,f_t,f_amt,f_cx,f_cy,f_blur
        section .text
flakes_make:
        push    rbx
        push    rbp
        push    r12
        push    r13
        push    r14
        push    r15
        lea     rdi, [fl_nm]                    ; development cache
        xor     esi, esi
        mov     eax, 2
        syscall
        test    eax, eax
        js      .grow
        mov     ebx, eax
        mov     edi, eax
        lea     rsi, [texH]
        mov     edx, TLV*KF*8
        xor     eax, eax
        syscall
        push    rax
        mov     edi, ebx
        mov     eax, 3
        syscall
        pop     rax
        cmp     rax, TLV*KF*8
        je      .ret
.grow:  mov     rdi, PLANE*5+4096
        call    rt_alloc
        mov     r12, rax
        lea     rsi, [pD]                       ; borrow the simulation for a while
        sub     rsp, 64
        mov     rdi, rsp
        mov     ecx, 5
.sv:    mov     rax, [rsi+rcx*8-8]
        mov     [rdi+rcx*8-8], rax
        dec     ecx
        jnz     .sv
        mov     eax, [simR]
        mov     [rsp+40], eax
        mov     eax, [simAcc]
        mov     [rsp+44], eax
        mov     rax, [lane_ptr]
        mov     [rsp+48], rax
        mov     eax, [simPar]
        mov     [rsp+56], eax
        xor     r13d, r13d                      ; which flake
.k:     lea     rdi, [pD]
        mov     rax, r12
        mov     ecx, 5
.pt:    mov     [rdi], rax
        add     rax, PLANE
        add     rdi, 8
        dec     ecx
        jnz     .pt
        mov     rdi, [pB]
        mov     rcx, NN*2
        xor     eax, eax
        rep     stosd
        call    seed
        mov     dword [simAcc], 0
        mov     r14d, r13d
        shl     r14d, 4
        lea     rax, [kf_w]
        add     r14, rax                        ; its weather
        xor     r15d, r15d
.f:     vcvtsi2ss xmm0, xmm0, r15d
        vmulss  xmm0, xmm0, [r14+4]
        vcvttss2si eax, xmm0
        add     eax, [r14]
        cmp     eax, 2370                       ; the last frame before the silence: that air stays
        jle     .in
        mov     eax, 2370
.in:    imul    rax, rax, 1
        mov     ecx, [score_nch]
        imul    rax, rcx
        shl     rax, 2
        add     rax, [lanes_base]
        mov     [lane_ptr], rax
        call    weather_set
        vmovss  xmm0, [rax+L_steps*4]
        vmulss  xmm0, xmm0, [r14+12]
        vaddss  xmm0, xmm0, [simAcc]
        vcvttss2si ebx, xmm0
        vcvtsi2ss xmm1, xmm1, ebx
        vsubss  xmm0, xmm0, xmm1
        vmovss  [simAcc], xmm0
.s:     test    ebx, ebx
        jz      .sd
        push    r12
        push    r13
        push    r14
        push    r15
        call    sim_step
        pop     r15
        pop     r14
        pop     r13
        pop     r12
        dec     ebx
        jmp     .s
.sd:    cmp     dword [simR], 150
        jge     .full
        inc     r15d
        cmp     r15d, [r14+8]
        jl      .f
.full:  ; thickness and steepness, level 0
        imul    rdi, r13, TLV*4
        lea     r8, [texH]
        add     r8, rdi
        lea     r9, [texE]
        add     r9, rdi
        vbroadcastss zmm20, [rt_half]
        mov     r10d, -(TN/2)
        ; scale every flake to the same reach: sample the lattice at simR/150
        vcvtsi2ss xmm1, xmm1, dword [simR]
        vmovk   zmm2, 0.0078125
        vmulss  xmm1, xmm1, xmm2
        vbroadcastss zmm21, xmm1
.ty:    vcvtsi2ss xmm0, xmm0, r10d
        vbroadcastss zmm22, xmm0
        vmulps  zmm22, zmm22, zmm21
        vcvtps2dq zmm22, zmm22
        vpaddk  zmm22, zmm22, C0
        vpmulk  zmm22, zmm22, N
        xor     ebp, ebp
.tx:    vpbroadcastd zmm0, ebp
        vpaddd  zmm0, zmm0, [rt_iotai]
        vpaddk  zmm0, zmm0, -(TN/2)
        vcvtdq2ps zmm0, zmm0
        vmulps  zmm0, zmm0, zmm21
        vcvtps2dq zmm0, zmm0
        vpaddk  zmm0, zmm0, C0
        vpaddd  zmm0, zmm0, zmm22
        mov     rsi, [pD]
        mov     rdi, [pC]
%macro THK 2                            ; %1 = thickness at offset %2
        kxnorw  k1, k1, k1
        vgatherdps zmm1{k1}, [rsi+zmm0*4+(%2)*4]
        vpmovd2m k2, zmm1
        kxnorw  k1, k1, k1
        vgatherdps %1{k1}, [rdi+zmm0*4+(%2)*4]
        vmovaps %1{k2}{z}, %1
%endmacro
        THK     zmm3, 0
        THK     zmm4, 1
        THK     zmm5, N
        THK     zmm6, -1
        THK     zmm7, -N
        vsubps  zmm8, zmm4, zmm6
        vsubps  zmm9, zmm5, zmm7
        vabs    zmm8, zmm8
        vabs    zmm9, zmm9
        vaddps  zmm8, zmm8, zmm9
        vmulk   zmm8, zmm8, 0.4
        vmink   zmm8, zmm8, 1.5
        vmovups [r8], zmm3
        vmovups [r9], zmm8
        add     r8, 64
        add     r9, 64
        add     ebp, 16
        cmp     ebp, TN
        jb      .tx
        inc     r10d
        cmp     r10d, TN/2
        jl      .ty
        ; levels
        imul    rdi, r13, TLV*4
        lea     r8, [texH]
        call    mips
        lea     r8, [texE]
        call    mips
        inc     r13d
        cmp     r13d, KF
        jb      .k
        lea     rsi, [pD]
        mov     ecx, 5
.rs:    mov     rax, [rsp+rcx*8-8]
        mov     [rsi+rcx*8-8], rax
        dec     ecx
        jnz     .rs
        mov     eax, [rsp+40]
        mov     [simR], eax
        mov     eax, [rsp+44]
        mov     [simAcc], eax
        mov     rax, [rsp+48]
        mov     [lane_ptr], rax
        mov     eax, [rsp+56]
        mov     [simPar], eax
        add     rsp, 64
        lea     rdi, [fl_nm]
        mov     esi, 0x241
        mov     edx, 0x1a4
        mov     eax, 2
        syscall
        test    eax, eax
        js      .ret
        mov     ebx, eax
        mov     edi, eax
        lea     rsi, [texH]
        mov     edx, TLV*KF*8
        mov     eax, 1
        syscall
        mov     edi, ebx
        mov     eax, 3
        syscall
.ret:   pop     r15
        pop     r14
        pop     r13
        pop     r12
        pop     rbp
        pop     rbx
        ret
mips:                                           ; r8 + rdi = level 0; scalar, small
        lea     r8, [r8+rdi]
        mov     r9d, TN
.l:     mov     eax, r9d
        imul    eax, r9d
        lea     r10, [r8+rax*4]                 ; next level
        mov     r11, r10
        mov     edx, r9d
        shr     edx, 1                          ; its height
.y:     mov     ecx, r9d
        shr     ecx, 1
        lea     rsi, [r8+r9*4]
.x:     vmovss  xmm0, [r8]
        vaddss  xmm0, xmm0, [r8+4]
        vaddss  xmm0, xmm0, [rsi]
        vaddss  xmm0, xmm0, [rsi+4]
        vmovk   zmm1, 0.25
        vmulss  xmm0, xmm0, xmm1
        vmovss  [r11], xmm0
        add     r8, 8
        add     rsi, 8
        add     r11, 4
        dec     ecx
        jnz     .x
        mov     r8, rsi
        dec     edx
        jnz     .y
        mov     r8, r10
        shr     r9d, 1
        mov     r11d, 6                         ; six times: (2 x itself + six neighbours) / 8, in place, inside the margin
.sm:    mov     edx, 1
.sy:    mov     eax, edx
        imul    eax, r9d
        lea     rsi, [r8+rax*4]
        mov     ecx, 1
.sx:    lea     rax, [rsi+r9*4]
        mov     rbp, rsi
        push    r9
        neg     r9
        lea     rbp, [rsi+r9*4]
        pop     r9
        vmovss  xmm0, [rsi+rcx*4]
        vaddss  xmm0, xmm0, xmm0
        vaddss  xmm0, xmm0, [rsi+rcx*4-4]
        vaddss  xmm0, xmm0, [rsi+rcx*4+4]
        vaddss  xmm0, xmm0, [rax+rcx*4]
        vaddss  xmm0, xmm0, [rax+rcx*4-4]
        vaddss  xmm0, xmm0, [rbp+rcx*4]
        vaddss  xmm0, xmm0, [rbp+rcx*4+4]
        vmovk   zmm1, 0.125
        vmulss  xmm0, xmm0, xmm1
        vmovss  [rsi+rcx*4], xmm0
        inc     ecx
        lea     eax, [r9-1]
        cmp     ecx, eax
        jb      .sx
        inc     edx
        cmp     edx, eax
        jb      .sy
        dec     r11d
        jnz     .sm
        cmp     r9d, TN/16
        ja      .l
        ret

; where every flake is now
flakes_set:
        mov     r8, [lane_ptr]
        SP      L_fdist, f_d
        SP      L_famt, f_amt
        SP      L_fx, f_cx
        SP      L_fy, f_cy
        SP      L_fblur, f_blur
        vmovss  xmm0, [timev]
        vmovss  [f_t], xmm0
        xor     ebx, ebx
.v:     vpbroadcastd zmm0, ebx
        vpaddd  zmm16, zmm0, [rt_iotai]
%macro RND 2                            ; %1 = 0..1, stream %2
        vpmulk  zmm0, zmm16, 0x9e3779b1
        vpaddk  zmm0, zmm0, %2
        call    vhashf
        vmovaps %1, zmm0
%endmacro
        RND     zmm17, 0x1234567                ; depth: from in front of the first distance to far behind
        vmulps  zmm0, zmm17, zmm17
        vmulk   zmm18, zmm0, 46.0
        vmulk   zmm1, zmm17, 6.0
        vaddps  zmm18, zmm18, zmm1
        vsubk   zmm18, zmm18, 8.6               ; z
        lea     rax, [fl_z]
        vmovaps [rax+rbx*4], zmm18
        vaddps  zmm19, zmm18, [f_d]{1to16}      ; distance from the lens
        vmaxk   zmm20, zmm19, 0.05
        vmovk   zmm0, 1.0
        vdivps  zmm20, zmm0, zmm20              ; 1/distance
        RND     zmm21, 0x2345671                ; place in a wide slab, falling and swaying
        vaddk   zmm22, zmm18, 11.0              ; half width grows with depth
        vsubk   zmm21, zmm21, 0.5
        vmulk   zmm0, zmm22, 2600.0
        vmulps  zmm21, zmm21, zmm0
        RND     zmm23, 0x3456712
        RND     zmm24, 0x4567123
        vmulk   zmm1, zmm24, 0.35
        vaddk   zmm1, zmm1, 0.30                ; how fast it falls
        vmulps  zmm1, zmm1, [f_t]{1to16}
        vmulk   zmm1, zmm1, 150.0
        vmulk   zmm2, zmm22, 1700.0             ; wrap height
        vdivps  zmm1, zmm1, zmm2
        vaddps  zmm23, zmm23, zmm1
        vfract  zmm23, zmm23, zmm3
        vsubk   zmm23, zmm23, 0.5
        vmulps  zmm23, zmm23, zmm2
        RND     zmm25, 0x5671234
        vmulk   zmm26, zmm25, 6.2831853
        vmulk   zmm0, zmm24, 0.5
        vaddk   zmm0, zmm0, 0.35
        vmulps  zmm0, zmm0, [f_t]{1to16}
        vaddps  zmm0, zmm0, zmm26
        call    vsin
        vma231k zmm21, zmm0, 70.0
        vsubps  zmm21, zmm21, [f_cx]{1to16}
        vsubps  zmm23, zmm23, [f_cy]{1to16}
        vmulps  zmm21, zmm21, zmm20
        vmulps  zmm23, zmm23, zmm20
        lea     rax, [fl_x]
        vmovaps [rax+rbx*4], zmm21
        lea     rax, [fl_y]
        vmovaps [rax+rbx*4], zmm23
        vmulps  zmm0, zmm21, zmm21              ; nothing crosses in front of ours
        vfmadd231ps zmm0, zmm23, zmm23
        vsqrtps zmm0, zmm0
        vsubk   zmm0, zmm0, 230.0
        vmulk   zmm0, zmm0, 0.006
        vsat    zmm0
        vpxord  zmm1, zmm1, zmm1
        vcmpps  k1, zmm18, zmm1, 14
        vmovk   zmm1, 1.0
        vmovaps zmm0{k1}, zmm1
        lea     rax, [fl_px]
        vmovaps [rax+rbx*4], zmm0
        RND     zmm27, 0x6712345                ; size
        vmulps  zmm0, zmm27, zmm27
        vmulk   zmm0, zmm0, 0.75
        vaddk   zmm0, zmm0, 0.35
        vmulps  zmm0, zmm0, zmm20
        vmulk   zmm27, zmm0, 523.0              ; radius, 1080p units
        ; tumbling: spin about its own axis, and a slow wobble of the plate
        vmulk   zmm0, zmm24, 0.7
        vsubk   zmm0, zmm0, 0.35
        vmulps  zmm0, zmm0, [f_t]{1to16}
        vaddps  zmm0, zmm0, zmm26
        call    vsincos
        vmovaps zmm28, zmm0                     ; spin s,c
        vmovaps zmm29, zmm1
        vmulk   zmm0, zmm25, 9.0
        vaddps  zmm0, zmm0, zmm26
        call    vsincos
        vmovaps zmm30, zmm0                     ; axis of the wobble
        vmovaps zmm31, zmm1
        vmulk   zmm0, zmm17, 40.0
        vmulk   zmm1, zmm25, 0.45
        vaddk   zmm1, zmm1, 0.25
        vfmadd231ps zmm0, zmm1, [f_t]{1to16}
        call    vsin
        vmulk   zmm0, zmm0, 1.25                ; tilt, radians
        vmovaps zmm15, zmm0
        call    vcos
        vabs    zmm0, zmm0
        vmaxk   zmm0, zmm0, 0.22
        vmovk   zmm1, 1.0
        vdivps  zmm14, zmm1, zmm0               ; 1/cos
        ; brightness: a plate flashes when it leans into the window
        vsubk   zmm0, zmm15, 0.55
        vmulps  zmm0, zmm0, zmm0
        vma132k zmm0, zmm1, 26.0
        vmulps  zmm0, zmm0, zmm0
        vmovk   zmm2, 2.4
        vdivps  zmm0, zmm2, zmm0
        vaddk   zmm0, zmm0, 0.55
        vmovaps zmm2, zmm19                     ; haze with distance, and nothing right at the lens
        vmaxk   zmm2, zmm2, 0.0
        vma231k zmm1, zmm2, 0.035
        vdivps  zmm0, zmm0, zmm1
        vsubk   zmm1, zmm19, 0.7
        vmulk   zmm1, zmm1, 1.6
        vsat    zmm1
        vmulps  zmm0, zmm0, zmm1
        vmulps  zmm0, zmm0, [f_amt]{1to16}
        lea     rax, [fl_px]
        vmulps  zmm0, zmm0, [rax+rbx*4]
        lea     rax, [fl_g]
        vmovaps [rax+rbx*4], zmm0
        ; circle of confusion against the plane in focus
        vmovk   zmm1, 1.0
        vbroadcastss zmm2, [f_d]
        vdivps  zmm1, zmm1, zmm2
        vsubps  zmm1, zmm20, zmm1
        vabs    zmm1, zmm1
        vmulps  zmm1, zmm1, [f_blur]{1to16}
        vmovaps zmm13, zmm1
        vmaxk   zmm27, zmm27, 0.5
        vmovk   zmm2, 128.0
        vdivps  zmm2, zmm2, zmm27               ; cells per 1080p unit
        vmovaps zmm3, zmm27
        vma132k zmm3, zmm1, 1.12
        vdivps  zmm3, zmm3, [c_px]{1to16}
        lea     rax, [fl_e]
        vmovaps [rax+rbx*4], zmm3
        vmaxps  zmm4, zmm1, [c_px]{1to16}       ; what one sample has to cover, in cells -> level
        vmulps  zmm0, zmm4, zmm2
        vmulk   zmm0, zmm0, 0.60
        vmaxk   zmm0, zmm0, 1.0
        call    vlog2
        vcvttps2dq zmm0, zmm0
        vpbroadcastd zmm1, [fl_four]
        vpminsd zmm0, zmm0, zmm1
        vmovaps zmm1, zmm13
        vmulk   zmm2, zmm27, 0.13               ; so far out of focus that only the lens is left: a disc of light
        vcmpps  k1, zmm1, zmm2, 14
        mov     eax, 9
        vpbroadcastd zmm0{k1}, eax
        lea     rax, [fl_l]
        vmovdqa32 [rax+rbx*4], zmm0
        vmulps  zmm3, zmm1, zmm1                ; its light is what the flake sends, spread over the disc
        vmulps  zmm4, zmm27, zmm27
        vma231k zmm3, zmm4, 0.2
        vsqrtps zmm5, zmm3
        vdivps  zmm4, zmm4, zmm3
        lea     rax, [fl_g]
        vmovaps zmm6, [rax+rbx*4]
        vmulps  zmm4, zmm4, zmm6
        vmulk   zmm4, zmm4, 0.10
        vmovaps [rax+rbx*4]{k1}, zmm4
        lea     rax, [fl_px]
        vdivps  zmm5, zmm5, [c_px]{1to16}
        vmovaps [rax+rbx*4], zmm5
        lea     rax, [fl_e]
        vaddk   zmm5, zmm5, 2.0
        vmovaps [rax+rbx*4]{k1}, zmm5
        vmovk   zmm2, 128.0
        vdivps  zmm2, zmm2, zmm27
        vmulps  zmm2, zmm2, [c_px]{1to16}       ; cells per pixel
        ; pixel -> plane: turn by the wobble axis, stretch, turn by the spin
        vmovaps zmm3, zmm31                     ; row 1: c  s
        vmovaps zmm4, zmm30
        vneg    zmm5, zmm30                     ; row 2: (-s c)/cos
        vmulps  zmm5, zmm5, zmm14
        vmulps  zmm6, zmm31, zmm14
        vmulps  zmm7, zmm29, zmm3
        vfmadd231ps zmm7, zmm28, zmm5           ; x = c*r1 + s*r2
        vmulps  zmm8, zmm29, zmm4
        vfmadd231ps zmm8, zmm28, zmm6
        vmulps  zmm9, zmm29, zmm5
        vfnmadd231ps zmm9, zmm28, zmm3          ; y = c*r2 - s*r1
        vmulps  zmm10, zmm29, zmm6
        vfnmadd231ps zmm10, zmm28, zmm4
        vmulk   zmm9, zmm9, 1.15470053838       ; to lattice axes
        vmulk   zmm10, zmm10, 1.15470053838
        vma231k zmm7, zmm9, -0.5
        vma231k zmm8, zmm10, -0.5
        vmulps  zmm7, zmm7, zmm2
        vmulps  zmm8, zmm8, zmm2
        vmulps  zmm9, zmm9, zmm2
        vmulps  zmm10, zmm10, zmm2
        lea     rax, [fl_a]
        vmovaps [rax+rbx*4], zmm7
        lea     rax, [fl_b]
        vmovaps [rax+rbx*4], zmm8
        lea     rax, [fl_c]
        vmovaps [rax+rbx*4], zmm9
        lea     rax, [fl_d]
        vmovaps [rax+rbx*4], zmm10
        vmulps  zmm0, zmm27, [rt_one]{1to16}
        lea     rax, [fl_r]
        vmovaps [rax+rbx*4], zmm0
        add     ebx, 16
        cmp     ebx, NFL
        jb      .v
        ret
        [section .rodata]
        align 4
fl_four: dd 4
        __?SECT?__

; one band of the picture: every flake of the side that is being drawn, clipped to it
flakes_band:
        mov     rbp, rsp
        and     rsp, -64
        sub     rsp, 256
        imul    r14d, edi, H/BANDS              ; first row
        lea     r15d, [r14d+H/BANDS]
        xor     r12d, r12d
.f:     lea     rax, [fl_g]
        vmovss  xmm0, [rax+r12*4]
        vmovk   zmm1, 0.0004
        vucomiss xmm0, xmm1
        jb      .n
        lea     rax, [fl_z]
        vmovss  xmm1, [rax+r12*4]
        vxorps  xmm2, xmm2, xmm2
        vcomiss xmm1, xmm2
        seta    al                              ; 1 = behind
        cmp     al, [fl_side]
        je      .n
        test    al, al                          ; nothing passes between the lens and the slide
        jnz     .bh
        cmp     dword [frame], 3690
        jl      .n
.bh:
        vbroadcastss zmm26, xmm0                ; light
        lea     rax, [fl_x]                     ; centre in pixels
        vmovss  xmm1, [rax+r12*4]
        vdivss  xmm1, xmm1, [c_px]
        vaddss  xmm1, xmm1, [rt_w2]
        lea     rax, [fl_y]
        vmovss  xmm2, [rax+r12*4]
        vdivss  xmm2, xmm2, [c_px]
        vaddss  xmm2, xmm2, [rt_h2]
        lea     rax, [fl_e]
        vmovss  xmm3, [rax+r12*4]
        vsubss  xmm4, xmm2, xmm3
        vaddss  xmm5, xmm2, xmm3
        vcvtss2si r8d, xmm4
        vcvtss2si r9d, xmm5
        cmp     r8d, r14d
        cmovl   r8d, r14d
        cmp     r9d, r15d
        cmovg   r9d, r15d
        cmp     r8d, r9d
        jge     .n
        vsubss  xmm4, xmm1, xmm3
        vaddss  xmm5, xmm1, xmm3
        vcvtss2si r10d, xmm4
        vcvtss2si r11d, xmm5
        xor     eax, eax
        test    r10d, r10d
        cmovs   r10d, eax
        mov     eax, W
        cmp     r11d, eax
        cmovg   r11d, eax
        cmp     r10d, r11d
        jge     .n
        and     r10d, -16
        vbroadcastss zmm24, xmm1
        vbroadcastss zmm25, xmm2
        lea     rax, [fl_l]
        mov     ecx, [rax+r12*4]
        cmp     ecx, 9
        je      .disc
        lea     rax, [lv_n]
        mov     edx, [rax+rcx*4]
        vpbroadcastd zmm27, edx                 ; side of this level
        lea     rax, [lv_s]
        vbroadcastss zmm28, [rax+rcx*4]
        lea     rax, [lv_o]
        mov     eax, [rax+rcx*4]
        mov     edx, r12d
        and     edx, KF-1
        imul    edx, edx, TLV
        add     eax, edx
        lea     rsi, [texH]
        lea     rsi, [rsi+rax*4]
        lea     rdi, [texE]
        lea     rdi, [rdi+rax*4]
%macro FB 2
        lea     rax, [%2]
        vbroadcastss %1, [rax+r12*4]
        vmulps  %1, %1, zmm28
%endmacro
        FB      zmm20, fl_a
        FB      zmm21, fl_b
        FB      zmm22, fl_c
        FB      zmm23, fl_d
.y:     vcvtsi2ss xmm0, xmm0, r8d
        vaddss  xmm0, xmm0, [rt_half]
        vbroadcastss zmm0, xmm0
        vsubps  zmm18, zmm0, zmm25
        imul    rax, r8, W*4
        lea     r13, [fbR]
        add     r13, rax
        mov     ebx, r10d
.x:     vpbroadcastd zmm0, ebx
        vpaddd  zmm0, zmm0, [rt_iotai]
        vcvtdq2ps zmm0, zmm0
        vaddk   zmm0, zmm0, 0.5
        vsubps  zmm0, zmm0, zmm24
        vmulps  zmm1, zmm0, zmm20
        vfmadd231ps zmm1, zmm18, zmm21          ; i
        vmulps  zmm2, zmm0, zmm22
        vfmadd231ps zmm2, zmm18, zmm23          ; j
        vcvtdq2ps zmm3, zmm27
        vmulk   zmm4, zmm3, 0.5
        vsubk   zmm5, zmm4, 0.5                 ; texel centres after averaging
        vaddps  zmm1, zmm1, zmm5
        vaddps  zmm2, zmm2, zmm5
        vsubk   zmm3, zmm3, 1.001
        vpxord  zmm4, zmm4, zmm4
        vcmpps  k3, zmm1, zmm4, 13
        vcmpps  k3{k3}, zmm2, zmm4, 13
        vcmpps  k3{k3}, zmm1, zmm3, 1
        vcmpps  k3{k3}, zmm2, zmm3, 1
        kortestw k3, k3
        jz      .nx
        vcvttps2dq zmm5, zmm1
        vcvttps2dq zmm6, zmm2
        vcvtdq2ps zmm7, zmm5
        vsubps  zmm1, zmm1, zmm7
        vcvtdq2ps zmm7, zmm6
        vsubps  zmm2, zmm2, zmm7
        vpmulld zmm6, zmm6, zmm27
        vpaddd  zmm5, zmm5, zmm6
        vpaddd  zmm6, zmm5, zmm27
        vpxord  zmm8, zmm8, zmm8
        vmovaps zmm9, zmm8
        vmovaps zmm10, zmm8
        vmovaps zmm11, zmm8
        vmovaps zmm12, zmm8
        kmovw   k1, k3
        vgatherdps zmm8{k1}, [rsi+zmm5*4]
        kmovw   k1, k3
        vgatherdps zmm9{k1}, [rsi+zmm5*4+4]
        kmovw   k1, k3
        vgatherdps zmm10{k1}, [rsi+zmm6*4]
        kmovw   k1, k3
        vgatherdps zmm11{k1}, [rsi+zmm6*4+4]
        kmovw   k1, k3
        vgatherdps zmm12{k1}, [rdi+zmm5*4]
        vaddps  zmm13, zmm9, zmm11              ; lean along i and j
        vsubps  zmm13, zmm13, zmm8
        vsubps  zmm13, zmm13, zmm10
        vaddps  zmm14, zmm10, zmm11
        vsubps  zmm14, zmm14, zmm8
        vsubps  zmm14, zmm14, zmm9
        vmix    zmm8, zmm9, zmm1
        vmix    zmm10, zmm11, zmm1
        vmix    zmm8, zmm10, zmm2               ; thickness
        vmovaps zmm9, zmm8
        vmulk   zmm9, zmm9, 0.80
        vmink   zmm9, zmm9, 1.0                 ; cover
        ; slope back in the picture's axes, against the light up left
        vmulps  zmm0, zmm13, zmm20
        vfmadd231ps zmm0, zmm14, zmm22
        vmulps  zmm1, zmm13, zmm21
        vfmadd231ps zmm1, zmm14, zmm23
        vaddps  zmm0, zmm0, zmm1
        vmulk   zmm0, zmm0, -0.55
        vaddk   zmm0, zmm0, 0.32
        vmaxk   zmm0, zmm0, 0.03
        vmulps  zmm1, zmm12, zmm0
        vmulk   zmm1, zmm1, 2.1
        vma231k zmm1, zmm9, 0.030
        vmulps  zmm1, zmm1, zmm26
        vmulk   zmm2, zmm9, 0.55                ; it hides a little of what is behind it
        vmulk   zmm3, zmm26, 3.0
        vmink   zmm3, zmm3, 1.0
        vmulps  zmm2, zmm2, zmm3
        vmovk   zmm3, 1.0
        vsubps  zmm2, zmm3, zmm2
        vmulps  zmm4, zmm2, [r13+rbx*4]
        vma231k zmm4, zmm1, 0.72
        vmovups [r13+rbx*4]{k3}, zmm4
        vmulps  zmm4, zmm2, [r13+rbx*4+PIX*4]
        vma231k zmm4, zmm1, 0.92
        vmovups [r13+rbx*4+PIX*4]{k3}, zmm4
        vmulps  zmm4, zmm2, [r13+rbx*4+PIX*8]
        vma231k zmm4, zmm1, 1.25
        vmovups [r13+rbx*4+PIX*8]{k3}, zmm4
.nx:    add     ebx, 16
        cmp     ebx, r11d
        jl      .x
        inc     r8d
        cmp     r8d, r9d
        jl      .y
        jmp     .n
.disc:  lea     rax, [fl_px]
        vbroadcastss zmm20, [rax+r12*4]
        vmovk   zmm0, 1.0
        vdivps  zmm21, zmm0, zmm20
.dy:    vcvtsi2ss xmm0, xmm0, r8d
        vaddss  xmm0, xmm0, [rt_half]
        vbroadcastss zmm0, xmm0
        vsubps  zmm18, zmm0, zmm25
        vmulps  zmm18, zmm18, zmm18
        imul    rax, r8, W*4
        lea     r13, [fbR]
        add     r13, rax
        mov     ebx, r10d
.dx:    vpbroadcastd zmm0, ebx
        vpaddd  zmm0, zmm0, [rt_iotai]
        vcvtdq2ps zmm0, zmm0
        vaddk   zmm0, zmm0, 0.5
        vsubps  zmm0, zmm0, zmm24
        vfmadd213ps zmm0, zmm0, zmm18
        vsqrtps zmm0, zmm0
        vmulps  zmm1, zmm0, zmm21               ; 0..1 across the disc
        vmovk   zmm2, 1.0
        vsubps  zmm2, zmm2, zmm1
        vmulk   zmm2, zmm2, 7.0
        vsat    zmm2
        vsmooth zmm2, zmm3
        vmulps  zmm1, zmm1, zmm1                ; a little brighter at the rim, as cheap glass does it
        vmulk   zmm1, zmm1, 0.55
        vaddk   zmm1, zmm1, 0.7
        vmulps  zmm2, zmm2, zmm1
        vmulps  zmm1, zmm2, zmm26
        vmovups zmm4, [r13+rbx*4]
        vma231k zmm4, zmm1, 0.62
        vmovups [r13+rbx*4], zmm4
        vmovups zmm4, [r13+rbx*4+PIX*4]
        vma231k zmm4, zmm1, 0.92
        vmovups [r13+rbx*4+PIX*4], zmm4
        vmovups zmm4, [r13+rbx*4+PIX*8]
        vma231k zmm4, zmm1, 1.45
        vmovups [r13+rbx*4+PIX*8], zmm4
        add     ebx, 16
        cmp     ebx, r11d
        jl      .dx
        inc     r8d
        cmp     r8d, r9d
        jl      .dy
.n:     inc     r12d
        cmp     r12d, NFL
        jb      .f
        mov     rsp, rbp
        ret
clear_row:
        imul    rdi, rdi, W*4
        lea     rax, [fbR]
        add     rdi, rax
        vpxord  zmm0, zmm0, zmm0
        mov     ecx, W*4
.x:     sub     ecx, 64
        vmovups [rdi+rcx], zmm0
        vmovups [rdi+rcx+PIX*4], zmm0
        lea     rax, [rdi+PIX*8]
        vmovups [rax+rcx], zmm0
        jnz     .x
        ret

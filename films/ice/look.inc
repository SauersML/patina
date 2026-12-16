; look.inc - how it is photographed. A slide under a macro lens, lit from behind by one cold window and one small warm lamp.
; Ice has no colour: every pixel of it is the light behind, bent by the slope of the thickness.
%define DG      5.2                     ; spacing of the mist on the glass, in lattice cells
        section .text
%macro SETKUNUSED 2                           ; [%1] = literal
        mov     dword [%1], __?float32?__(%2)
%endmacro
film_draw:
        mov     r8, [lane_ptr]
        vbroadcastss zmm0, [r8+L_rot*4]
        call    vsincos
        vmovss  [c_us], xmm0
        vmovss  [c_uc], xmm1
        vmulss  xmm0, xmm0, [r8+L_s*4]
        vmulss  xmm1, xmm1, [r8+L_s*4]
        vmovss  [c_sa], xmm0
        vmovss  [c_ca], xmm1
        SP      L_cx, c_cx
        SP      L_cy, c_cy
        SP      L_kx, c_kx
        SP      L_ky, c_ky
        SP      L_film, c_film
        SP      L_mist, c_mist
        SP      L_key, c_key
        SP      L_warm, c_warm
        SP      L_ringl, c_ringl
        vmovss  xmm0, [r8+L_fade*4]
        vmovk   zmm1, 1.3
        vmulss  xmm0, xmm0, xmm1
        vmovss  [rt_exposure], xmm0
        vmovss  xmm0, [rt1080]
        vcvtsi2ss xmm1, xmm1, dword [hdim]
        vdivss  xmm0, xmm0, xmm1
        vmovss  [c_px], xmm0                    ; 1080p units per pixel
        vmulss  xmm0, xmm0, [r8+L_s*4]
        vmovss  [c_fp], xmm0                    ; lattice cells per pixel
        vbroadcastss zmm0, [r8+L_kang*4]
        vsubk   zmm0, zmm0, 2.30
        call    vsincos                         ; where the window stands
        vmulk   zmm1, zmm1, 0.60
        vmulk   zmm0, zmm0, 0.60
        vmovss  [e_kx], xmm1
        vmovss  [e_ky], xmm0
        vmulk   zmm2, zmm1, -0.95
        vmulk   zmm3, zmm0, -0.80
        vmovss  [e_wx], xmm2
        vmovss  [e_wy], xmm3
%macro EM 4                             ; [%1] = lane %2 * %3 * literal
        vmovss  xmm0, [%2]
        vmovk   zmm1, %3
        vmulss  xmm0, xmm0, xmm1
        vmovss  [%1], xmm0
%endmacro
        EM      e_kr, c_key, 2.7, 0
        EM      e_kg, c_key, 3.5, 0
        EM      e_kb, c_key, 4.7, 0
        EM      e_wr, c_warm, 0.60, 0
        EM      e_wg, c_warm, 0.25, 0
        EM      e_wb, c_warm, 0.07, 0
        EM      e_br, c_key, 0.0014, 0
        EM      e_bg, c_key, 0.0045, 0
        EM      e_bb, c_key, 0.0150, 0
        EM      e_sr, c_key, 0.014, 0
        EM      e_sg, c_key, 0.050, 0
        EM      e_sb, c_key, 0.115, 0
        PFOR    clear_row, H
        call    flakes_set
        mov     dword [fl_side], 0
        PFOR    flakes_band, BANDS
        PFOR    look_row, H
        mov     dword [fl_side], 1
        PFOR    flakes_band, BANDS
        mov     r8, [lane_ptr]
        SP      L_dof, c_dof
        vxorps  xmm1, xmm1, xmm1
        vcomiss xmm0, xmm1
        jbe     .nodof
        mov     dword [c_dscl], 0x3f800000
        PFOR    dof_copy, H
        PFOR    dof_row, H
        mov     dword [c_dscl], 0x3eb33333      ; a second, small aperture (.35) fills what lies between the first looks
        PFOR    dof_copy, H
        PFOR    dof_row, H
.nodof: ret

; the lens: the slide is tilted, so only a line of it is in focus. 24 looks through the aperture, further apart where it is not
dof_copy:
        imul    rdi, rdi, W*4
        lea     rsi, [fbR]
        add     rsi, rdi
        lea     rdx, [fbX]
        add     rdx, rdi
        mov     ecx, W*4
.x:     sub     ecx, 64
        vmovups zmm0, [rsi+rcx]
        vmovups zmm1, [rsi+rcx+PIX*4]
        lea     rax, [rsi+PIX*8]
        vmovups zmm2, [rax+rcx]
        vmovups [rdx+rcx], zmm0
        vmovups [rdx+rcx+PIX*4], zmm1
        lea     rax, [rdx+PIX*8]
        vmovups [rax+rcx], zmm2
        test    ecx, ecx
        jnz     .x
        ret
        [section .rodata]
        align 4
dof_tab:
        dd 0.144338, 0.000000
        dd -0.184342, 0.168873
        dd 0.028216, -0.321513
        dd 0.232352, 0.303061
        dd -0.426394, -0.075423
        dd 0.403917, -0.256939
        dd -0.135102, 0.502574
        dd -0.257656, -0.496098
        dd 0.559008, 0.204148
        dd -0.581554, 0.240059
        dd 0.280346, -0.599088
        dd 0.207172, 0.660490
        dd -0.624413, -0.361858
        dd 0.732506, -0.161042
        dd -0.447035, 0.635866
        dd -0.103279, -0.796974
        dd 0.634015, 0.534345
        dd -0.853183, 0.035285
        dd 0.622329, -0.619306
        dd -0.041632, 0.900426
        dd -0.592154, -0.709592
        dd 0.938033, 0.126206
        dd -0.794790, 0.553000
        dd 0.217178, -0.965402
        __?SECT?__
dof_row:
        imul    r13, rdi, W*4
        lea     rax, [fbR]
        add     r13, rax
        vcvtsi2ss xmm0, xmm0, edi
        vbroadcastss zmm20, xmm0
        vaddss  xmm0, xmm0, [rt_half]
        vsubss  xmm0, xmm0, [rt_h2]
        vmulss  xmm0, xmm0, [c_px]
        vmulss  xmm0, xmm0, [c_ky]
        vbroadcastss zmm21, xmm0
        vbroadcastss zmm22, [c_px]
        lea     rsi, [fbX]
        lea     rdx, [rsi+PIX*4]
        lea     rcx, [rsi+PIX*8]
        mov     eax, H-1
        vpbroadcastd zmm26, eax
        mov     eax, W-1
        vpbroadcastd zmm27, eax
        mov     eax, W
        vpbroadcastd zmm28, eax
        vpxord  zmm29, zmm29, zmm29
        xor     ebx, ebx
.x:     vpbroadcastd zmm0, ebx
        vpaddd  zmm0, zmm0, [rt_iotai]
        vcvtdq2ps zmm23, zmm0
        vaddk   zmm0, zmm23, 0.5
        vsubps  zmm0, zmm0, [rt_w2]{1to16}
        vmulps  zmm0, zmm0, zmm22
        vfmadd132ps zmm0, zmm21, [c_kx]{1to16}
        vabs    zmm0, zmm0
        vsubk   zmm0, zmm0, 0.016
        vmaxk   zmm0, zmm0, 0.0
        vmulps  zmm0, zmm0, [c_dof]{1to16}
        vdivps  zmm24, zmm0, zmm22              ; radius in pixels
        vcmpk   k1, zmm24, gt, 0.6
        vmulps  zmm24, zmm24, [c_dscl]{1to16}
        vcvtps2dq zmm0, zmm23                   ; the aperture is turned at random in every pixel, so no pattern can form
        vcvtps2dq zmm1, zmm20
        vpmulk  zmm0, zmm0, 0x27d4eb2f
        vpmulk  zmm1, zmm1, 0x165667b1
        vpaddd  zmm0, zmm0, zmm1
        vpaddd  zmm0, zmm0, [c_dscl]{1to16}
        call    vhashf
        vmulk   zmm0, zmm0, 6.2831853
        call    vsincos
        vmulps  zmm30, zmm0, zmm24
        vmulps  zmm31, zmm1, zmm24
        kortestw k1, k1
        jz      .nx
        vpxord  zmm16, zmm16, zmm16
        vmovaps zmm17, zmm16
        vmovaps zmm18, zmm16
        lea     r8, [dof_tab]
        mov     r9d, 24
.s:     vmovaps zmm0, zmm23
        vfmadd231ps zmm0, zmm31, [r8]{1to16}
        vfnmadd231ps zmm0, zmm30, [r8+4]{1to16}
        vmovaps zmm1, zmm20
        vfmadd231ps zmm1, zmm30, [r8]{1to16}
        vfmadd231ps zmm1, zmm31, [r8+4]{1to16}
        vcvtps2dq zmm0, zmm0
        vcvtps2dq zmm1, zmm1
        vpmaxsd zmm0, zmm0, zmm29
        vpminsd zmm0, zmm0, zmm27
        vpmaxsd zmm1, zmm1, zmm29
        vpminsd zmm1, zmm1, zmm26
        vpmulld zmm1, zmm1, zmm28
        vpaddd  zmm0, zmm0, zmm1
        kxnorw  k2, k2, k2
        vgatherdps zmm2{k2}, [rsi+zmm0*4]
        kxnorw  k2, k2, k2
        vgatherdps zmm3{k2}, [rdx+zmm0*4]
        kxnorw  k2, k2, k2
        vgatherdps zmm4{k2}, [rcx+zmm0*4]
        vaddps  zmm16, zmm16, zmm2
        vaddps  zmm17, zmm17, zmm3
        vaddps  zmm18, zmm18, zmm4
        add     r8, 8
        dec     r9d
        jnz     .s
        vmulk   zmm16, zmm16, 0.0416666667
        vmulk   zmm17, zmm17, 0.0416666667
        vmulk   zmm18, zmm18, 0.0416666667
        vmovups [r13+rbx*4]{k1}, zmm16
        vmovups [r13+rbx*4+PIX*4]{k1}, zmm17
        vmovups [r13+rbx*4+PIX*8]{k1}, zmm18
.nx:    add     ebx, 16
        cmp     ebx, W
        jb      .x
        ret
        section .bss
        alignb 64
fbX:    resd PIX*3
        section .text

%define S_X     rsp+0*64
%define S_Y     rsp+1*64
%define S_WX    rsp+2*64
%define S_WY    rsp+3*64
%define S_H     rsp+4*64
%define S_GX    rsp+5*64                ; slope, screen axes
%define S_GY    rsp+6*64
%define S_GL    rsp+7*64
%define S_COV   rsp+8*64
%define S_R     rsp+9*64
%define S_G     rsp+10*64
%define S_B     rsp+11*64
%define S_VX    rsp+12*64
%define S_VY    rsp+13*64
%define S_IR    rsp+14*64
%define S_IG    rsp+15*64
%define S_IB    rsp+16*64
%define S_FP    rsp+17*64
%define S_QX    rsp+18*64
%define S_QY    rsp+19*64
%define S_QM    rsp+20*64
%define S_ST    rsp+21*64
%define S_DX    rsp+22*64
%define S_DY    rsp+23*64

; one channel of the light behind: %1 = out, bend (zmm8,zmm9) * %2 + view (zmm10,zmm11); %3 = r|g|b. uses zmm0-5
%macro LIGHT 3
        vmovaps zmm0, zmm10
        vma231k zmm0, zmm8, %2
        vmovaps zmm1, zmm11
        vma231k zmm1, zmm9, %2
        vmulps  zmm2, zmm0, [e_kx]{1to16}       ; a slow gradient toward the window
        vfmadd231ps zmm2, zmm1, [e_ky]{1to16}
        vma132k zmm2, zmm12, 1.7                ; zmm12 = .38
        vsat    zmm2
        vmulps  zmm2, zmm2, zmm2
        vmulps  zmm2, zmm2, zmm2
        vbroadcastss %1, [e_b%3]
        vfmadd231ps %1, zmm2, [e_s%3]{1to16}
        vsubps  zmm2, zmm0, [e_kx]{1to16}       ; the window
        vsubps  zmm3, zmm1, [e_ky]{1to16}
        vmulps  zmm2, zmm2, zmm2
        vfmadd231ps zmm2, zmm3, zmm3
        vma132k zmm2, zmm13, 27.0               ; zmm13 = 1
        vmulps  zmm2, zmm2, zmm2
        vbroadcastss zmm3, [e_k%3]
        vdivps  zmm3, zmm3, zmm2
        vaddps  %1, %1, zmm3
        vsubps  zmm2, zmm0, [e_wx]{1to16}       ; the lamp
        vsubps  zmm3, zmm1, [e_wy]{1to16}
        vmulps  zmm2, zmm2, zmm2
        vfmadd231ps zmm2, zmm3, zmm3
        vma132k zmm2, zmm13, 42.0
        vmulps  zmm2, zmm2, zmm2
        vbroadcastss zmm3, [e_w%3]
        vdivps  zmm3, zmm3, zmm2
        vaddps  %1, %1, zmm3
%endmacro

look_row:
        mov     rbp, rsp
        and     rsp, -64
        sub     rsp, 32*64
        mov     r12, rdi
        imul    r13, rdi, W*4
        lea     rax, [fbR]
        add     r13, rax
        vcvtsi2ss xmm0, xmm0, edi
        vaddss  xmm0, xmm0, [rt_half]
        vsubss  xmm0, xmm0, [rt_h2]
        vmulss  xmm0, xmm0, [c_px]
        vbroadcastss zmm0, xmm0
        vmovaps [S_Y], zmm0
        xor     ebx, ebx
.px:    vpbroadcastd zmm0, ebx
        vpaddd  zmm0, zmm0, [rt_iotai]
        vcvtdq2ps zmm0, zmm0
        vaddk   zmm0, zmm0, 0.5
        vsubps  zmm0, zmm0, [rt_w2]{1to16}
        vmulps  zmm0, zmm0, [c_px]{1to16}
        vmovaps [S_X], zmm0
        vmovaps zmm1, [S_Y]
        vmulk   zmm2, zmm0, 0.00020             ; the lens sees each point from its own angle
        vmulk   zmm3, zmm1, 0.00020
        vmovaps [S_VX], zmm2
        vmovaps [S_VY], zmm3
        vmovk   zmm4, 1.0
        vfmadd231ps zmm4, zmm0, [c_kx]{1to16}
        vfmadd231ps zmm4, zmm1, [c_ky]{1to16}
        vmovk   zmm5, 1.0
        vdivps  zmm4, zmm5, zmm4
        vmulps  zmm5, zmm4, [c_fp]{1to16}
        vmovaps [S_FP], zmm5
        vmulps  zmm2, zmm0, [c_ca]{1to16}
        vfnmadd231ps zmm2, zmm1, [c_sa]{1to16}
        vmulps  zmm3, zmm0, [c_sa]{1to16}
        vfmadd231ps zmm3, zmm1, [c_ca]{1to16}
        vfmadd213ps zmm2, zmm4, [c_cx]{1to16}
        vfmadd213ps zmm3, zmm4, [c_cy]{1to16}
        vmovaps [S_WX], zmm2
        vmovaps [S_WY], zmm3
; ---- the lattice under this pixel: 14 cells, a smooth six-sided kernel, value and slope
        vmulk   zmm4, zmm3, 1.15470053838       ; j
        vmovaps zmm5, zmm2
        vma231k zmm5, zmm4, -0.5                ; i
        vaddk   zmm4, zmm4, 768.0
        vaddk   zmm5, zmm5, 768.0
        vmaxk   zmm4, zmm4, 3.0
        vmaxk   zmm5, zmm5, 3.0
        vmink   zmm4, zmm4, 1532.0
        vmink   zmm5, zmm5, 1532.0
        vfloor  zmm6, zmm4
        vfloor  zmm7, zmm5
        vsubps  zmm4, zmm4, zmm6                ; fj
        vsubps  zmm5, zmm5, zmm7                ; fi
        vcvtps2dq zmm6, zmm6
        vcvtps2dq zmm7, zmm7
        vpmulk  zmm6, zmm6, N
        vpaddd  zmm31, zmm6, zmm7
        vmovaps zmm30, zmm5
        vma231k zmm30, zmm4, 0.5
        vneg    zmm30, zmm30                    ; from the pixel to lattice corner (0,0)
        vmulk   zmm29, zmm4, -0.8660254
        vpxord  zmm20, zmm20, zmm20             ; w
        vmovaps zmm21, zmm20                    ; w h
        vmovaps zmm22, zmm20                    ; w glow
        vmovaps zmm23, zmm20                    ; dw x
        vmovaps zmm24, zmm20
        vmovaps zmm25, zmm20                    ; dw x h
        vmovaps zmm26, zmm20
        vpxord  zmm28, zmm28, zmm28
        vmovk   zmm27, 1.0
        mov     rsi, [pP]
%macro TAP 4                            ; di, dj, and where that cell lies: di+dj/2, dj*sqrt(3)/2
        [section .rodata align=4]
        align 4
%%ox:   dd %3
%%oy:   dd %4
        __?SECT?__
        vaddps  zmm0, zmm30, [%%ox]{1to16}
        vaddps  zmm1, zmm29, [%%oy]{1to16}
        vmulps  zmm2, zmm0, zmm0
        vfmadd231ps zmm2, zmm1, zmm1
        opk3    vfnmadd132ps, zmm2, zmm27, 0.3333333333
        vmaxps  zmm2, zmm2, zmm28               ; q
        vmulps  zmm3, zmm2, zmm2                ; q^2
        vmulps  zmm2, zmm2, zmm3                ; q^3
        kxnorw  k1, k1, k1
        vpgatherdd zmm4{k1}, [rsi+zmm31*4+((%1)+(%2)*N)*4]
        vpandk  zmm5, zmm4, 0xffff
        vpsrld  zmm4, zmm4, 16
        vcvtdq2ps zmm5, zmm5
        vcvtdq2ps zmm4, zmm4
        vaddps  zmm20, zmm20, zmm2
        vfmadd231ps zmm21, zmm2, zmm5
        vfmadd231ps zmm22, zmm2, zmm4
        vmulps  zmm0, zmm0, zmm3
        vmulps  zmm1, zmm1, zmm3
        vaddps  zmm23, zmm23, zmm0
        vaddps  zmm24, zmm24, zmm1
        vfmadd231ps zmm25, zmm0, zmm5
        vfmadd231ps zmm26, zmm1, zmm5
%endmacro
        TAP     0,-1, -0.5, -0.8660254
        TAP     1,-1, 0.5, -0.8660254
        TAP     2,-1, 1.5, -0.8660254
        TAP     -1,0, -1.0, 0.0000000
        TAP     0,0, 0.0, 0.0000000
        TAP     1,0, 1.0, 0.0000000
        TAP     2,0, 2.0, 0.0000000
        TAP     -1,1, -0.5, 0.8660254
        TAP     0,1, 0.5, 0.8660254
        TAP     1,1, 1.5, 0.8660254
        TAP     2,1, 2.5, 0.8660254
        TAP     -1,2, 0.0, 1.7320508
        TAP     0,2, 1.0, 1.7320508
        TAP     1,2, 2.0, 1.7320508
        vmovk   zmm0, 1.0
        vdivps  zmm0, zmm0, zmm20
        vmulps  zmm1, zmm21, zmm0               ; h (packed units)
        vmulps  zmm2, zmm22, zmm0               ; glow
        vfnmadd231ps zmm25, zmm23, zmm1
        vfnmadd231ps zmm26, zmm24, zmm1
        vmulps  zmm3, zmm25, zmm0
        vmulps  zmm4, zmm26, zmm0
        vmulk   zmm1, zmm1, 1.6666666667e-4
        vmulk   zmm3, zmm3, 3.3333333333e-4
        vmulk   zmm4, zmm4, 3.3333333333e-4
        vmulk   zmm2, zmm2, 6.25e-5
        vmovaps [S_H], zmm1
        vmovaps [S_GL], zmm2
        vbroadcastss zmm5, [c_uc]
        vbroadcastss zmm6, [c_us]
        vmulps  zmm7, zmm3, zmm5                ; slope in the camera's axes
        vfmadd231ps zmm7, zmm4, zmm6
        vmulps  zmm8, zmm4, zmm5
        vfnmadd231ps zmm8, zmm3, zmm6
        vmovaps [S_GX], zmm7
        vmovaps [S_GY], zmm8
        vmulps  zmm2, zmm3, zmm3
        vfmadd231ps zmm2, zmm4, zmm4
        vsqrtps zmm2, zmm2
        vmulps  zmm2, zmm2, [S_FP]
        vaddk   zmm2, zmm2, 0.03
        vsubk   zmm1, zmm1, 0.42
        vdivps  zmm1, zmm1, zmm2
        vaddk   zmm1, zmm1, 0.5
        vsat    zmm1
        vmovaps [S_COV], zmm1

; ---- behind: the light itself, and the mist that has not frozen yet
        vmovk   zmm12, 0.38
        vmovk   zmm13, 1.0
        vmovaps zmm10, [S_VX]
        vmovaps zmm11, [S_VY]
        vpxord  zmm8, zmm8, zmm8
        vmovaps zmm9, zmm8
        LIGHT   zmm14, 1.0, r
        LIGHT   zmm15, 1.0, g
        LIGHT   zmm16, 1.0, b
        vmulk   zmm14, zmm14, 0.34
        vmulk   zmm15, zmm15, 0.34
        vmulk   zmm16, zmm16, 0.40
        vaddps  zmm14, zmm14, [r13+rbx*4]       ; the others, out there
        vaddps  zmm15, zmm15, [r13+rbx*4+PIX*4]
        vaddps  zmm16, zmm16, [r13+rbx*4+PIX*8]
        vmovaps [S_R], zmm14
        vmovaps [S_G], zmm15
        vmovaps [S_B], zmm16
        call    mist
        vmovaps zmm17, [S_QM]
        vptestmd k1, zmm17, zmm17
        kortestw k1, k1
        jz      .nomist
        vmovk   zmm12, 0.38
        vmovk   zmm13, 1.0
        vmovaps zmm10, [S_VX]
        vmovaps zmm11, [S_VY]
        vmovaps zmm8, [S_QX]                    ; a droplet shows the world upside down
        vmovaps zmm9, [S_QY]
        LIGHT   zmm14, -0.95, r
        LIGHT   zmm15, -0.95, g
        LIGHT   zmm16, -0.95, b
        vmulps  zmm0, zmm8, zmm8
        vfmadd231ps zmm0, zmm9, zmm9            ; darker toward the rim
        vmulps  zmm0, zmm0, zmm0
        vmovk   zmm1, 1.05
        vsubps  zmm1, zmm1, zmm0
        vmaxk   zmm1, zmm1, 0.0
        vmulps  zmm14, zmm14, zmm1
        vmulps  zmm15, zmm15, zmm1
        vmulps  zmm16, zmm16, zmm1
        vmovaps zmm18, [S_R]
        vmovaps zmm19, [S_G]
        vmovaps zmm20, [S_B]
        vmix    zmm18, zmm14, zmm17
        vmix    zmm19, zmm15, zmm17
        vmix    zmm20, zmm16, zmm17
        vmovaps [S_R], zmm18
        vmovaps [S_G], zmm19
        vmovaps [S_B], zmm20
.nomist:
        vmovaps zmm0, [S_COV]
        vptestmd k1, zmm0, zmm0
        kortestw k1, k1
        jz      .put

; ---- the ice
        vmovaps zmm0, [S_WX]                    ; the surface is never quite flat
        vmovaps zmm1, [S_WY]
        vmulk   zmm0, zmm0, 0.21
        vmulk   zmm1, zmm1, 0.21
        call    n2
        vmulk   zmm20, zmm0, 0.030
        vmovaps zmm0, [S_WY]
        vmovaps zmm1, [S_WX]
        vmulk   zmm0, zmm0, 0.23
        vmulk   zmm1, zmm1, 0.19
        vaddk   zmm1, zmm1, 71.3
        call    n2
        vmulk   zmm21, zmm0, 0.030
        vmovaps zmm22, [S_GX]
        vmovaps zmm23, [S_GY]
        vmulps  zmm0, zmm22, zmm22
        vfmadd231ps zmm0, zmm23, zmm23
        vsqrtps zmm24, zmm0
        vmovaps zmm0, [S_H]
        vmulk   zmm0, zmm0, 150.0
        call    vcos
        vmovaps zmm25, zmm0
        vmulps  zmm1, zmm24, [S_FP]             ; steps finer than two pixels melt into the slope
        vmovk   zmm2, 1.35
        vma231k zmm2, zmm1, -70.0
        vsat    zmm2
        vmulps  zmm25, zmm25, zmm2
        vmovaps zmm0, [S_H]
        vmulk   zmm0, zmm0, 37.0
        call    vcos
        vmulps  zmm1, zmm24, [S_FP]
        vmovk   zmm2, 1.35
        vma231k zmm2, zmm1, -17.0
        vsat    zmm2
        vmulps  zmm0, zmm0, zmm2
        vmulk   zmm25, zmm25, 0.42
        vma231k zmm25, zmm0, 0.16
        vaddk   zmm25, zmm25, 1.0
        vfmadd231ps zmm20, zmm22, zmm25
        vfmadd231ps zmm21, zmm23, zmm25
        vmovk   zmm13, 1.0
        vmulk   zmm8, zmm20, 1.9               ; bend
        vmulk   zmm9, zmm21, 1.9
        vmulps  zmm0, zmm8, zmm8
        vfmadd231ps zmm0, zmm9, zmm9
        vmovaps zmm22, zmm0                     ; steepness^2
        vma132k zmm0, zmm13, 0.55
        vrsqrt14ps zmm0, zmm0
        vmulps  zmm8, zmm8, zmm0
        vmulps  zmm9, zmm9, zmm0
        vmovaps [S_DX], zmm8
        vmovaps [S_DY], zmm9
        vmovaps [S_ST], zmm22
        vmovk   zmm12, 0.46
        vmovk   zmm13, 1.0
        vmovaps zmm10, [S_VX]
        vmovaps zmm11, [S_VY]
        LIGHT   zmm14, 0.965, r                 ; blue bends a little more than red
        LIGHT   zmm15, 1.0, g
        LIGHT   zmm16, 1.05, b
        vmulk   zmm0, zmm22, 0.55               ; steep walls lose light: the dark outline of every facet
        vaddk   zmm0, zmm0, 1.0
        vmovk   zmm1, 1.0
        vdivps  zmm0, zmm1, zmm0
        vmulps  zmm14, zmm14, zmm0
        vmulps  zmm15, zmm15, zmm0
        vmulps  zmm16, zmm16, zmm0
        ; the front of the ice mirrors the window too: thin bright lines where a wall leans just so
        vsubk   zmm0, zmm8, -0.50
        vsubk   zmm1, zmm9, -0.42
        vmulps  zmm2, zmm0, zmm0
        vfmadd231ps zmm2, zmm1, zmm1
        vma132k zmm2, zmm13, 70.0
        vmulps  zmm2, zmm2, zmm2
        vbroadcastss zmm3, [c_key]
        vmulk   zmm3, zmm3, 1.9
        vdivps  zmm3, zmm3, zmm2
        vaddps  zmm14, zmm14, zmm3
        vaddps  zmm15, zmm15, zmm3
        vma231k zmm16, zmm3, 1.08
        ; the chord: a full ring of light, so that walls facing any way shine at once, and the thin plates show their colours
        vbroadcastss zmm0, [c_ringl]
        vcmpk   k1, zmm0, gt, 0.001
        kortestw k1, k1
        jz      .noring
        vmovaps zmm26, zmm0
        LANE    zmm1, L_flash                   ; while the chord sounds the ring follows its front; later it is simply there
        vcmpk   k1, zmm1, gt, 0.0
        vmulps  zmm26{k1}, zmm0, [S_GL]
        vaddps  zmm0, zmm8, zmm10
        vaddps  zmm1, zmm9, zmm11
        vmulps  zmm2, zmm0, zmm0
        vfmadd231ps zmm2, zmm1, zmm1
        vsqrtps zmm27, zmm2
        vmovaps zmm17, [S_H]
        vmulk   zmm17, zmm17, 8.5
        vma231k zmm17, zmm8, 2.2
        vma231k zmm17, zmm9, 1.4
%macro RINGL 4
        vmulk   zmm0, zmm17, %2
        call    vcos
        vmulk   zmm0, zmm0, 0.46
        vaddk   zmm0, zmm0, 0.54
        vmulps  zmm0, zmm0, [c_film]{1to16}
        vmulk   zmm0, zmm0, %4
        vmulk   zmm1, zmm27, %3
        vsubk   zmm1, zmm1, 0.62
        vmulps  zmm1, zmm1, zmm1
        vma132k zmm1, zmm13, 16.0
        vmulps  zmm1, zmm1, zmm1
        vmovk   zmm2, 10.0
        vdivps  zmm1, zmm2, zmm1
        vaddps  zmm0, zmm0, zmm1
        vfmadd231ps %1, zmm0, zmm26
%endmacro
        RINGL   zmm14, 0.86, 0.94, 0.24
        RINGL   zmm15, 1.0, 1.0, 0.26
        RINGL   zmm16, 1.15, 1.08, 0.40
        LANE    zmm1, L_flash
        vcmpk   k1, zmm1, gt, 0.0
        kortestw k1, k1
        jnz     .novoice
.noring:
        ; a voice's light travels inside the ice and leaves it at the ridges and walls
        vmovaps zmm0, [S_GL]
        vmovaps zmm1, [S_ST]
        vmink   zmm1, zmm1, 1.6
        vmulk   zmm1, zmm1, 1.5
        vaddk   zmm1, zmm1, 0.22
        vmulps  zmm0, zmm0, zmm1
        vmovaps zmm1, [S_FP]                    ; seen from far away it still has to carry
        vmulk   zmm1, zmm1, 0.55
        vaddk   zmm1, zmm1, 1.0
        vmulps  zmm0, zmm0, zmm1
        vma231k zmm14, zmm0, 2.60
        vma231k zmm15, zmm0, 1.18
        vma231k zmm16, zmm0, 0.40
.novoice:
        vmovaps zmm0, [S_COV]
        vmovaps zmm18, [S_R]
        vmovaps zmm19, [S_G]
        vmovaps zmm20, [S_B]
        vmix    zmm18, zmm14, zmm0
        vmix    zmm19, zmm15, zmm0
        vmix    zmm20, zmm16, zmm0
        vmovaps [S_R], zmm18
        vmovaps [S_G], zmm19
        vmovaps [S_B], zmm20
.put:   vmovaps zmm0, [S_R]
        vmovups [r13+rbx*4], zmm0
        vmovaps zmm0, [S_G]
        vmovups [r13+rbx*4+PIX*4], zmm0
        vmovaps zmm0, [S_B]
        vmovups [r13+rbx*4+PIX*8], zmm0
        add     ebx, 16
        cmp     ebx, W
        jb      .px
        mov     rsp, rbp
        ret

; The mist: fine drops on the glass, each as big as the vapour around it allows. The crystal drinks the air, so the drops near
; it shrink and are gone before it arrives (Wegener, Bergeron, Findeisen). Called with the caller's frame 8 bytes up.
mist:
%define MO 8
        vpxord  zmm0, zmm0, zmm0
        vmovaps [S_QM+MO], zmm0
        vmovaps [S_QX+MO], zmm0
        vmovaps [S_QY+MO], zmm0
        vbroadcastss zmm31, [c_mist]
        vcmpk   k1, zmm31, gt, 0.002
        kortestw k1, k1
        jz      .r
        vmovk   zmm0, DG
        vmovaps zmm16, [S_WX+MO]
        vmovaps zmm17, [S_WY+MO]
        vdivps  zmm18, zmm16, zmm0
        vdivps  zmm19, zmm17, zmm0
        vsubk   zmm18, zmm18, 0.5
        vsubk   zmm19, zmm19, 0.5
        vfloor  zmm18, zmm18
        vfloor  zmm19, zmm19
        mov     rsi, [pD]
%assign oy 0
%rep 2
%assign ox 0
%rep 2
        vaddk   zmm20, zmm18, ox %+ .0
        vaddk   zmm21, zmm19, oy %+ .0
        vcvtps2dq zmm0, zmm20
        vcvtps2dq zmm1, zmm21
        vpmulk  zmm0, zmm0, 0x27d4eb2f
        vpmulk  zmm1, zmm1, 0x165667b1
        vpaddd  zmm0, zmm0, zmm1
        call    vhash
        vpandk  zmm1, zmm0, 0x3ff
        vpsrld  zmm2, zmm0, 10
        vpandk  zmm2, zmm2, 0x3ff
        vpsrld  zmm3, zmm0, 20
        vcvtdq2ps zmm1, zmm1
        vcvtdq2ps zmm2, zmm2
        vcvtdq2ps zmm3, zmm3
        vmulk   zmm1, zmm1, 0.00078125
        vmulk   zmm2, zmm2, 0.00078125
        vmulk   zmm3, zmm3, 2.4414e-4           ; 0..1
        vaddk   zmm1, zmm1, 0.1
        vaddk   zmm2, zmm2, 0.1
        vaddps  zmm20, zmm20, zmm1
        vaddps  zmm21, zmm21, zmm2
        vmulk   zmm20, zmm20, DG                ; centre
        vmulk   zmm21, zmm21, DG
        vmulk   zmm1, zmm21, 1.15470053838      ; vapour there
        vmovaps zmm2, zmm20
        vma231k zmm2, zmm1, -0.5
        vaddk   zmm1, zmm1, 768.0
        vaddk   zmm2, zmm2, 768.0
        vmaxk   zmm1, zmm1, 0.0
        vmaxk   zmm2, zmm2, 0.0
        vmink   zmm1, zmm1, 1535.0
        vmink   zmm2, zmm2, 1535.0
        vcvtps2dq zmm1, zmm1
        vcvtps2dq zmm2, zmm2
        vpmulk  zmm1, zmm1, N
        vpaddd  zmm1, zmm1, zmm2
        kxnorw  k1, k1, k1
        vgatherdps zmm4{k1}, [rsi+zmm1*4]
        vmulps  zmm3, zmm3, zmm3
        vmulps  zmm5, zmm3, zmm3
        vmulk   zmm3, zmm5, 0.30                ; most are tiny, a few are large
        vaddk   zmm3, zmm3, 0.085
        vsubk   zmm4, zmm4, 0.30
        vmulk   zmm4, zmm4, 1.9
        vmink   zmm4, zmm4, 1.0
        vmaxk   zmm4, zmm4, 0.0
        vmulps  zmm4, zmm4, zmm31
        vsqrtps zmm4, zmm4
        vmulps  zmm3, zmm3, zmm4
        vmulk   zmm3, zmm3, DG                  ; radius, cells
        vmaxk   zmm3, zmm3, 1.0e-4
        vsubps  zmm5, zmm16, zmm20
        vsubps  zmm6, zmm17, zmm21
        vmulps  zmm7, zmm5, zmm5
        vfmadd231ps zmm7, zmm6, zmm6
        vsqrtps zmm7, zmm7
        vsubps  zmm7, zmm3, zmm7
        vdivps  zmm7, zmm7, [S_FP+MO]
        vaddk   zmm7, zmm7, 0.5
        vsat    zmm7                            ; how much of the pixel it covers
        vdivps  zmm8, zmm3, [S_FP+MO]           ; a drop under a pixel fades instead of flickering
        vmulk   zmm8, zmm8, 1.6
        vmink   zmm8, zmm8, 1.0
        vmulps  zmm7, zmm7, zmm8
        vcmpps  k1, zmm7, [S_QM+MO], 14
        vdivps  zmm5, zmm5, zmm3
        vdivps  zmm6, zmm6, zmm3
        vbroadcastss zmm8, [c_uc]
        vbroadcastss zmm9, [c_us]
        vmulps  zmm10, zmm5, zmm8
        vfmadd231ps zmm10, zmm6, zmm9
        vmulps  zmm11, zmm6, zmm8
        vfnmadd231ps zmm11, zmm5, zmm9
        vmovaps [S_QX+MO]{k1}, zmm10
        vmovaps [S_QY+MO]{k1}, zmm11
        vmovaps [S_QM+MO]{k1}, zmm7
%assign ox ox+1
%endrep
%assign oy oy+1
%endrep
.r:     ret

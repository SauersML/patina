; flock.inc - birds to light: every bird is a fleck whose darkness is the area its wings turn to us; flecks add up as optical depth.
%define TPAD    32
%define TW      (W+2*TPAD)
%define TTOP    (H/2)                   ; rows kept above the frame, for the water to reflect
%define TH      (H+TTOP)
%define KSC     (W/1920.0)
%define SHUT    0.5
        section .bss
        alignb 64
tau_p:  resq MAXT                       ; per thread: optical depth, then depth * haze (planes of TW*TH)
tau_s:  resq 1                          ; the sum
flim:   resd 4
k_ksc:  resd 1
        alignb 64
cam:    resd 16                         ; ex ey ez  rx ry rz  ux uy uz  fx fy fz  focal
camp:   resd 16                         ; one frame earlier
        section .text
flock_init:
        vmovdqu xmm0, [ilim]
        vcvtdq2ps xmm0, xmm0
        vmovups [flim], xmm0
        vcvtsi2ss xmm0, xmm0, dword [iW]
        vdivss  xmm0, xmm0, [k_1920]
        vmovss  [k_ksc], xmm0
        xor     ebx, ebx
.a:     mov     rdi, TW*TH*8+4096
        call    rt_alloc
        add     rax, 1024
        mov     [tau_p+rbx*8], rax
        inc     ebx
        cmp     ebx, [rt_nthreads]
        jb      .a
        mov     rax, [tau_p]
        mov     [tau_s], rax
        ret
cam_load:                                       ; cam, camp from the lanes (no blur across a cut)
        mov     rax, [lane_ptr]
        lea     rsi, [rax+L_EX0*4]
        lea     rdi, [cam]
        mov     ecx, 13
        rep movsd
        vmovss  xmm0, [rax+L_cut*4]
        cmp     dword [frame], 0
        je      .same
        vucomiss xmm0, [rt_half]
        ja      .same
        mov     ecx, [score_nch]
        shl     rcx, 2
        sub     rax, rcx
.same:  lea     rsi, [rax+L_EX0*4]
        lea     rdi, [camp]
        mov     ecx, 13
        rep movsd
        ret
tau_clear:                                      ; edi = thread plane row block
        mov     eax, edi
        xor     edx, edx
        mov     ecx, 32
        div     ecx                             ; eax = thread, edx = block
        mov     rsi, [tau_p+rax*8]
        mov     eax, TW*TH/4                    ; bytes*8/32 per block
        imul    rax, rdx
        add     rsi, rax
        mov     ecx, TW*TH/4/64
        vpxord  zmm0, zmm0, zmm0
.l:     vmovntps [rsi], zmm0
        add     rsi, 64
        dec     ecx
        jnz     .l
        ret
flock_draw:
        call    cam_load
        mov     esi, [rt_nthreads]
        shl     esi, 5
        lea     rdi, [tau_clear]
        call    rt_pfor
        mov     esi, [nb]
        add     esi, 1023
        shr     esi, 10
        jz      .r
        lea     rdi, [splat_chunk]
        call    rt_pfor
        call    falcon
        PFOR    tau_sum, TH/8
.r:     ret
tau_sum:                                        ; eight rows of every plane into the first thread's
        imul    rdi, rdi, TW*8*4
        mov     r8d, 2
.pl:    mov     rsi, [tau_p]
        add     rsi, rdi
        mov     ecx, [rt_nthreads]
.t:     dec     ecx
        jz      .n
        mov     rdx, [tau_p+rcx*8]
        add     rdx, rdi
        mov     eax, TW*8*4
.l:     sub     eax, 64
        vmovaps zmm0, [rsi+rax]
        vaddps  zmm0, zmm0, [rdx+rax]
        vmovaps [rsi+rax], zmm0
        jnz     .l
        jmp     .t
.n:     add     rdi, TW*TH*4
        dec     r8d
        jnz     .pl
        ret
%macro PROJ 7                                   ; dot(p - e, axis at cam+%5) -> %1 ; p in %2 %3 %4 (already relative), %6 cam
        vmulps  %1, %2, [%6+(%5)*4]{1to16}
        vfmadd231ps %1, %3, [%6+(%5)*4+4]{1to16}
        vfmadd231ps %1, %4, [%6+(%5)*4+8]{1to16}
%endmacro
; frame of the stack: 16-float slots
%define S_CX    [rsp]
%define S_CY    [rsp+64]
%define S_A     [rsp+128]
%define S_B     [rsp+192]
%define S_C     [rsp+256]
%define S_AMP   [rsp+320]
%define S_HW    [rsp+384]
%define S_HH    [rsp+448]
%define S_HZ    [rsp+512]
%define S_J     [rsp+576]
%define S_MX    [rsp+640]
%define S_MY    [rsp+704]
%define SFR     (13*64)
%define KQ      7.0
splat_chunk:
        shl     edi, 10
        mov     ebx, edi
        lea     r12d, [rdi+1024]
        mov     eax, [nb]
        cmp     r12d, eax
        cmova   r12d, eax
        mov     r14, [tau_p+rsi*8]
        mov     r15, [lane_ptr]
        push    rbp
        mov     rbp, rsp
        sub     rsp, SFR+8
        and     rsp, -64
        vmovss  xmm0, [cam+48]
        vmulss  xmm0, xmm0, [k_ksc]
        vbroadcastss zmm31, xmm0                ; focal, px
        vmovss  xmm0, [camp+48]
        vmulss  xmm0, xmm0, [k_ksc]
        vbroadcastss zmm30, xmm0
.b16:   cmp     ebx, r12d
        jae     .done
        vmovups zmm16, [qAx+rbx*4]
        vmovups zmm17, [qAy+rbx*4]
        vmovups zmm18, [qAz+rbx*4]
        vmovups zmm19, [qAvx+rbx*4]
        vmovups zmm20, [qAvy+rbx*4]
        vmovups zmm21, [qAvz+rbx*4]
        ; ---- where it was a frame ago
        vmovk   zmm0, DT
        vmovaps zmm1, zmm16
        vmovaps zmm2, zmm17
        vmovaps zmm3, zmm18
        vfnmadd231ps zmm1, zmm0, zmm19
        vfnmadd231ps zmm2, zmm0, zmm20
        vfnmadd231ps zmm3, zmm0, zmm21
        vsubps  zmm1, zmm1, [camp+0]{1to16}
        vsubps  zmm2, zmm2, [camp+4]{1to16}
        vsubps  zmm3, zmm3, [camp+8]{1to16}
        PROJ    zmm4, zmm1, zmm2, zmm3, 3, camp, 0
        PROJ    zmm5, zmm1, zmm2, zmm3, 6, camp, 0
        PROJ    zmm6, zmm1, zmm2, zmm3, 9, camp, 0
        vmaxk   zmm6, zmm6, 0.2
        vdivps  zmm6, zmm30, zmm6
        vmulps  zmm28, zmm4, zmm6               ; previous screen offset
        vmulps  zmm29, zmm5, zmm6
        ; ---- where it is
        vsubps  zmm0, zmm16, [cam+0]{1to16}
        vsubps  zmm1, zmm17, [cam+4]{1to16}
        vsubps  zmm2, zmm18, [cam+8]{1to16}
        PROJ    zmm4, zmm0, zmm1, zmm2, 3, cam, 0
        PROJ    zmm5, zmm0, zmm1, zmm2, 6, cam, 0
        PROJ    zmm6, zmm0, zmm1, zmm2, 9, cam, 0
        vcmpk   k1, zmm6, gt, 0.7               ; in front of us
        mov     eax, r12d                       ; and alive
        sub     eax, ebx
        mov     ecx, 0xffff
        cmp     eax, 16
        jge     .fl
        bzhi    ecx, ecx, eax
.fl:    kmovw   k2, ecx
        kandw   k1, k1, k2
        vcmpk   k1{k1}, zmm17, gt, -500.0
        vdivps  zmm7, zmm31, zmm6               ; px per metre
        vmovups S_J, zmm7
        vmulps  zmm8, zmm4, zmm7
        vmulps  zmm9, zmm5, zmm7
        vsubps  zmm28, zmm8, zmm28              ; motion over one frame
        vsubps  zmm29, zmm9, zmm29
        vneg    zmm29, zmm29
        vmovups S_MX, zmm28
        vmovups S_MY, zmm29
        vaddps  zmm8, zmm8, [rt_w2]{1to16}
        vbroadcastss zmm10, [rt_h2]
        vsubps  zmm9, zmm10, zmm9
        vmovups S_CX, zmm8
        vmovups S_CY, zmm9
        vcmpps  k1{k1}, zmm8, [flim+0]{1to16}, 14
        vcmpps  k1{k1}, zmm8, [flim+4]{1to16}, 1
        vcmpps  k1{k1}, zmm9, [flim+8]{1to16}, 14
        vcmpps  k1{k1}, zmm9, [flim+12]{1to16}, 1
        kortestw k1, k1
        jz      .next
        kmovw   r13d, k1
        ; ---- unit vector to the bird
        vmulps  zmm3, zmm0, zmm0
        vfmadd231ps zmm3, zmm1, zmm1
        vfmadd231ps zmm3, zmm2, zmm2
        vrsqrt14ps zmm4, zmm3
        vmulps  zmm0, zmm0, zmm4
        vmulps  zmm1, zmm1, zmm4
        vmulps  zmm2, zmm2, zmm4
        vmulps  zmm3, zmm3, zmm4                ; distance
        ; ---- its axes: f along the flight, n the wings' normal, s = f x n the span
        vmovups zmm22, [qAnx+rbx*4]
        vmovups zmm23, [qAny+rbx*4]
        vmovups zmm24, [qAnz+rbx*4]
        vmulps  zmm4, zmm19, zmm19
        vfmadd231ps zmm4, zmm20, zmm20
        vfmadd231ps zmm4, zmm21, zmm21
        vmaxk   zmm4, zmm4, 0.01
        vrsqrt14ps zmm4, zmm4
        vmulps  zmm19, zmm19, zmm4
        vmulps  zmm20, zmm20, zmm4
        vmulps  zmm21, zmm21, zmm4
        vmulps  zmm25, zmm20, zmm24
        vfnmadd231ps zmm25, zmm21, zmm23
        vmulps  zmm26, zmm21, zmm22
        vfnmadd231ps zmm26, zmm19, zmm24
        vmulps  zmm27, zmm19, zmm23
        vfnmadd231ps zmm27, zmm20, zmm22
        ; ---- area turned to us
        vmulps  zmm10, zmm0, zmm22
        vfmadd231ps zmm10, zmm1, zmm23
        vfmadd231ps zmm10, zmm2, zmm24          ; n.e
        vmulps  zmm11, zmm0, zmm25
        vfmadd231ps zmm11, zmm1, zmm26
        vfmadd231ps zmm11, zmm2, zmm27          ; s.e
        vmulps  zmm12, zmm0, zmm19
        vfmadd231ps zmm12, zmm1, zmm20
        vfmadd231ps zmm12, zmm2, zmm21          ; f.e
        vabs    zmm10, zmm10
        vabs    zmm11, zmm11
        vmovaps zmm13, zmm3
        vmovups zmm0, [qAph+rbx*4]
        vmulk   zmm0, zmm0, 6.2831853
        call    vsin
        vmulk   zmm0, zmm0, 0.75                ; the wings' angle
        vmovaps zmm14, zmm0
        call    vsin
        vabs    zmm15, zmm0                     ; |sin|
        vmovk   zmm1, 1.0
        vfnmadd231ps zmm1, zmm0, zmm0
        vsqrtps zmm14, zmm1                     ; cos
        vmulps  zmm0, zmm10, zmm14
        vmulps  zmm1, zmm11, zmm15
        vmulk   zmm1, zmm1, 0.55
        vmaxps  zmm0, zmm0, zmm1
        vmulk   zmm0, zmm0, 0.0240              ; wings, m^2
        vmovk   zmm1, 1.0
        vfnmadd231ps zmm1, zmm12, zmm12
        vmaxk   zmm1, zmm1, 0.05
        vsqrtps zmm1, zmm1
        vma231k zmm0, zmm1, 0.0032              ; the body
        vbroadcastss zmm12, [r15+L_dark*4]
        vmulps  zmm0, zmm0, zmm12
        vmulps  zmm0, zmm0, zmm7
        vmulps  zmm12, zmm0, zmm7               ; px^2
        ; ---- its shape on the film: covariance of span, body, beat and motion
        vmulk   zmm0, zmm14, 0.105
        vmulps  zmm0, zmm0, zmm7
        PROJ    zmm1, zmm25, zmm26, zmm27, 3, cam, 0
        PROJ    zmm2, zmm25, zmm26, zmm27, 6, cam, 0
        vmulps  zmm1, zmm1, zmm0
        vmulps  zmm2, zmm2, zmm0
        vmovk   zmm8, 0.27
        vfmadd231ps zmm8, zmm1, zmm1            ; xx
        vmulps  zmm9, zmm1, zmm2                ; xy (y up, negated below)
        vmovk   zmm10, 0.27
        vfmadd231ps zmm10, zmm2, zmm2           ; yy
        PROJ    zmm1, zmm19, zmm20, zmm21, 3, cam, 0
        PROJ    zmm2, zmm19, zmm20, zmm21, 6, cam, 0
        vmulk   zmm0, zmm7, 0.052
        vmulps  zmm1, zmm1, zmm0
        vmulps  zmm2, zmm2, zmm0
        vfmadd231ps zmm8, zmm1, zmm1
        vfmadd231ps zmm9, zmm1, zmm2
        vfmadd231ps zmm10, zmm2, zmm2
        PROJ    zmm1, zmm22, zmm23, zmm24, 3, cam, 0
        PROJ    zmm2, zmm22, zmm23, zmm24, 6, cam, 0
        vmulk   zmm0, zmm15, 0.08
        vaddk   zmm0, zmm0, 0.008
        vmulps  zmm0, zmm0, zmm7
        vmulps  zmm1, zmm1, zmm0
        vmulps  zmm2, zmm2, zmm0
        vfmadd231ps zmm8, zmm1, zmm1
        vfmadd231ps zmm9, zmm1, zmm2
        vfmadd231ps zmm10, zmm2, zmm2
        vneg    zmm9, zmm9
        vmulk   zmm1, zmm28, 0.14435
        vmulk   zmm2, zmm29, 0.14435
        vmaxk   zmm1, zmm1, -8.0
        vmink   zmm1, zmm1, 8.0
        vmaxk   zmm2, zmm2, -8.0
        vmink   zmm2, zmm2, 8.0
        vfmadd231ps zmm8, zmm1, zmm1
        vfmadd231ps zmm9, zmm1, zmm2
        vfmadd231ps zmm10, zmm2, zmm2
        vmulps  zmm0, zmm8, zmm10
        vfnmadd231ps zmm0, zmm9, zmm9           ; det
        vmovk   zmm1, 1.0
        vdivps  zmm1, zmm1, zmm0
        vmulps  zmm2, zmm10, zmm1
        vmovups S_A, zmm2
        vmulps  zmm2, zmm8, zmm1
        vmovups S_C, zmm2
        vmulps  zmm2, zmm9, zmm1
        vmulk   zmm2, zmm2, -2.0
        vmovups S_B, zmm2
        vsqrtps zmm0, zmm0
        vmulk   zmm0, zmm0, 5.4977871
        vdivps  zmm0, zmm12, zmm0
        vmink   zmm0, zmm0, 3.2
        vmovups S_AMP, zmm0
        vmulk   zmm8, zmm8, 7.0
        vsqrtps zmm8, zmm8
        vmovups S_HW, zmm8
        vmulk   zmm10, zmm10, 7.0
        vsqrtps zmm10, zmm10
        vmovups S_HH, zmm10
        vbroadcastss zmm0, [r15+L_haze*4]       ; air between
        vmulps  zmm0, zmm0, zmm13
        vneg    zmm0, zmm0
        call    vexp
        vmovk   zmm1, 1.0
        vsubps  zmm0, zmm1, zmm0
        vmovups S_HZ, zmm0
        ; ---- lay them down
.one:   tzcnt   eax, r13d
        jc      .next
        btr     r13d, eax
        vmovss  xmm0, [rsp+576+rax*4]
        vucomiss xmm0, [k_near]
        ja      .near
        vmovss  xmm1, [rsp+64+rax*4]            ; cy
        vmovss  xmm2, [rsp+448+rax*4]           ; hh
        vsubss  xmm3, xmm1, xmm2
        vaddss  xmm4, xmm1, xmm2
        vrndscaless xmm3, xmm3, xmm3, 10
        vcvttss2si ecx, xmm3                    ; first row
        vrndscaless xmm4, xmm4, xmm4, 9
        vcvttss2si edx, xmm4                    ; last row
        cmp     ecx, -TTOP
        jge     .c1
        mov     ecx, -TTOP
.c1:    cmp     edx, H-1
        jle     .c2
        mov     edx, H-1
.c2:    sub     edx, ecx
        jl      .one
        vmovss  xmm5, [rsp+rax*4]               ; cx
        vmovss  xmm6, [rsp+384+rax*4]           ; hw
        vsubss  xmm7, xmm5, xmm6
        vrndscaless xmm7, xmm7, xmm7, 10
        vcvttss2si esi, xmm7                    ; first column
        vaddss  xmm8, xmm5, xmm6
        vrndscaless xmm8, xmm8, xmm8, 9
        vcvttss2si r9d, xmm8
        sub     r9d, esi
        jl      .one
        cmp     r9d, 31
        jle     .c4
        mov     r9d, 31
.c4:    vcvtsi2ss xmm7, xmm7, esi
        vsubss  xmm7, xmm7, xmm5                ; dx of the first column
        vbroadcastss zmm7, xmm7
        vaddps  zmm7, zmm7, [rt_iota]
        vmulps  zmm8, zmm7, [rsp+192+rax*4]{1to16}      ; b dx
        vmulps  zmm9, zmm7, zmm7
        vmulps  zmm9, zmm9, [rsp+128+rax*4]{1to16}      ; a dx^2
        vbroadcastss zmm10, [rsp+256+rax*4]     ; c
        vbroadcastss zmm11, [rsp+320+rax*4]     ; amp
        vmulps  zmm12, zmm11, [rsp+512+rax*4]{1to16}
        vcvtsi2ss xmm13, xmm13, ecx
        vsubss  xmm13, xmm13, xmm1
        vbroadcastss zmm13, xmm13               ; dy
        lea     edi, [ecx+TTOP]
        imul    rdi, rdi, TW
        movsxd  rsi, esi
        lea     rdi, [rdi+rsi+TPAD]
        lea     rdi, [r14+rdi*4]
        cmp     r9d, 16
        jge     .wide
.row:   vmovaps zmm0, zmm8
        vfmadd231ps zmm0, zmm10, zmm13
        vfmadd213ps zmm0, zmm13, zmm9
        vmovk   zmm1, 1.0
        opk3    vfnmadd231ps, zmm1, zmm0, 0.14285714
        vmaxk   zmm1, zmm1, 0.0
        vmulps  zmm2, zmm1, zmm1
        vmulps  zmm1, zmm1, zmm2
        vmovups zmm3, [rdi]
        vfmadd231ps zmm3, zmm1, zmm11
        vmovups [rdi], zmm3
        vmovups zmm3, [rdi+TW*TH*4]
        vfmadd231ps zmm3, zmm1, zmm12
        vmovups [rdi+TW*TH*4], zmm3
        vaddk   zmm13, zmm13, 1.0
        add     rdi, TW*4
        dec     edx
        jns     .row
        jmp     .one
.wide:  vaddk   zmm14, zmm7, 16.0
        vmulps  zmm15, zmm14, [rsp+192+rax*4]{1to16}
        vmulps  zmm14, zmm14, zmm14
        vmulps  zmm14, zmm14, [rsp+128+rax*4]{1to16}
.wrow:
%macro WR 3
        vmovaps zmm0, %1
        vfmadd231ps zmm0, zmm10, zmm13
        vfmadd213ps zmm0, zmm13, %2
        vmovk   zmm1, 1.0
        opk3    vfnmadd231ps, zmm1, zmm0, 0.14285714
        vmaxk   zmm1, zmm1, 0.0
        vmulps  zmm2, zmm1, zmm1
        vmulps  zmm1, zmm1, zmm2
        vmovups zmm3, [rdi+%3]
        vfmadd231ps zmm3, zmm1, zmm11
        vmovups [rdi+%3], zmm3
        vmovups zmm3, [rdi+TW*TH*4+%3]
        vfmadd231ps zmm3, zmm1, zmm12
        vmovups [rdi+TW*TH*4+%3], zmm3
%endmacro
        WR      zmm8, zmm9, 0
        WR      zmm15, zmm14, 64
        vaddk   zmm13, zmm13, 1.0
        add     rdi, TW*4
        dec     edx
        jns     .wrow
        jmp     .one
.near:  call    near_bird
        jmp     .one
.next:  vmovss  xmm0, [camp+48]
        vmulss  xmm0, xmm0, [k_ksc]
        vbroadcastss zmm30, xmm0
        vmovss  xmm0, [cam+48]
        vmulss  xmm0, xmm0, [k_ksc]
        vbroadcastss zmm31, xmm0
        add     ebx, 16
        jmp     .b16
.done:  mov     rsp, rbp
        pop     rbp
        ret

; ---- a bird close enough to have wings: polygons with soft edges, four instants inside the shutter
; rax = slot of the splat frame, rbx+rax = bird, r14 = tau planes. The falcon comes through here too (nb_go with its own numbers).
        section .rodata
        align 4
; body, in its own length: along f, across
nb_body: dd 0.118,0.000, 0.100,0.0085, 0.080,0.0145, 0.060,0.0150, 0.022,0.0215, -0.030,0.0190, -0.064,0.0095, -0.118,0.0180, -0.112,0.0, -0.118,-0.0180, -0.064,-0.0095, -0.030,-0.0190, 0.022,-0.0215
k_near: dd 22.0
ilim:   dd 1-TPAD, W+TPAD-1, 30-TTOP, H+20
iW:     dd W
k_1920: dd 1920.0
nb_lag: dd 0.14
        section .text
%define Q_M     rsp                     ; 3 rows x (base, f, s, n)
%define Q_POLY  rsp+64                  ; x, y pairs
%define Q_EDGE  rsp+192                 ; nx, ny, c
%define Q_F     rsp+400
%define Q_BL    rsp+404                 ; edge softness, px
%define Q_AMP   rsp+408
%define Q_HZ    rsp+412
%define Q_SC    rsp+416                 ; size
%define Q_C1    rsp+420                 ; inner wing cos sin, outer cos sin
%define Q_S1    rsp+424
%define Q_C2    rsp+428
%define Q_S2    rsp+432
%define Q_SD    rsp+436
%define Q_PH    rsp+440
%define Q_MX    rsp+444
%define Q_MY    rsp+448
%define Q_OX    rsp+452
%define Q_OY    rsp+456
%define Q_BW    rsp+460                 ; body's billboard axis: 2 screen numbers
%define Q_BH    rsp+464
%define Q_SWP   rsp+468                 ; 0 spread .. 1 folded
%define Q_FL    rsp+472                 ; flap amplitude
%macro D3 4
        vmulss  xmm0, %1, [cam+co]
        vfmadd231ss xmm0, %2, [cam+co+4]
        vfmadd231ss xmm0, %3, [cam+co+8]
        vmovss  [Q_M+ro+%4], xmm0
%endmacro
falcon: mov     rax, [lane_ptr]
        vmovss  xmm0, [rax+L_fvis*4]
        vucomiss xmm0, [rt_half]
        jb      .no
        vmovss  xmm8, [rax+L_FX*4]
        vmovss  xmm9, [rax+L_FY*4]
        vmovss  xmm10, [rax+L_FZ*4]
        vsubss  xmm1, xmm8, [cam]
        vsubss  xmm2, xmm9, [cam+4]
        vsubss  xmm3, xmm10, [cam+8]
        vmulss  xmm0, xmm1, [cam+36]
        vfmadd231ss xmm0, xmm2, [cam+40]
        vfmadd231ss xmm0, xmm3, [cam+44]
        vucomiss xmm0, [rt_one]
        jb      .no
        mov     r14, [tau_p]
        push    rbx
        push    r12
        push    r13
        push    rbp
        mov     rbp, rsp
        sub     rsp, 512
        and     rsp, -64
        vmovss  xmm11, [rax+L_FVX*4]
        vmovss  xmm12, [rax+L_FVY*4]
        vmovss  xmm13, [rax+L_FVZ*4]
        vmovss  xmm4, [k_dt]
        vmulss  xmm4, xmm4, [cam+48]
        vmulss  xmm4, xmm4, [k_ksc]
        vdivss  xmm4, xmm4, xmm0                ; px a frame per m/s
        vmulss  xmm1, xmm11, [cam+12]
        vfmadd231ss xmm1, xmm12, [cam+16]
        vfmadd231ss xmm1, xmm13, [cam+20]
        vmulss  xmm1, xmm1, xmm4
        vmovss  [Q_MX], xmm1
        vmulss  xmm1, xmm11, [cam+24]
        vfmadd231ss xmm1, xmm12, [cam+28]
        vfmadd231ss xmm1, xmm13, [cam+32]
        vmulss  xmm1, xmm1, xmm4
        vxorps  xmm2, xmm2, xmm2
        vsubss  xmm1, xmm2, xmm1
        vmovss  [Q_MY], xmm1
        mov     dword [Q_PH], 0
        mov     dword [Q_HZ], 0
        mov     dword [Q_FL], __?float32?__(0.25)
        mov     dword [Q_SC], __?float32?__(3.6)
        vmovss  xmm0, [rax+L_fswp*4]
        vmovss  [Q_SWP], xmm0
        vmovss  xmm14, [k_p3]                   ; it shows us its back
        vmovss  xmm15, [rt_one]
        vmovss  xmm16, [k_m7]
        jmp     nb_go
.no:    ret
near_bird:
        push    rbx
        push    r12
        push    r13
        push    rbp
        mov     rbp, rsp
        lea     rcx, [rsp+40]                   ; the splat frame
        lea     rdx, [rbx+rax]
        sub     rsp, 512
        and     rsp, -64
        vmovss  xmm0, [qAph+rdx*4]
        vmovss  [Q_PH], xmm0
        vmovss  xmm0, [rcx+640+rax*4]
        vmovss  [Q_MX], xmm0
        vmovss  xmm0, [rcx+704+rax*4]
        vmovss  [Q_MY], xmm0
        vmovss  xmm0, [rcx+512+rax*4]
        vmovss  [Q_HZ], xmm0
        mov     dword [Q_SC], 0x3f800000
        mov     dword [Q_SWP], 0
        mov     dword [Q_FL], __?float32?__(0.95)
        ; axes
        vmovss  xmm8, [qAx+rdx*4]
        vmovss  xmm9, [qAy+rdx*4]
        vmovss  xmm10, [qAz+rdx*4]
        vmovss  xmm11, [qAvx+rdx*4]
        vmovss  xmm12, [qAvy+rdx*4]
        vmovss  xmm13, [qAvz+rdx*4]
        vmovss  xmm14, [qAnx+rdx*4]
        vmovss  xmm15, [qAny+rdx*4]
        vmovss  xmm16, [qAnz+rdx*4]
nb_go:  vmulss  xmm0, xmm11, xmm11
        vfmadd231ss xmm0, xmm12, xmm12
        vfmadd231ss xmm0, xmm13, xmm13
        vsqrtss xmm0, xmm0, xmm0
        vdivss  xmm11, xmm11, xmm0
        vdivss  xmm12, xmm12, xmm0
        vdivss  xmm13, xmm13, xmm0
        vsubss  xmm8, xmm8, [cam]
        vsubss  xmm9, xmm9, [cam+4]
        vsubss  xmm10, xmm10, [cam+8]
        vmulss  xmm17, xmm12, xmm16             ; s = f x n
        vfnmadd231ss xmm17, xmm13, xmm15
        vmulss  xmm18, xmm13, xmm14
        vfnmadd231ss xmm18, xmm11, xmm16
        vmulss  xmm19, xmm11, xmm15
        vfnmadd231ss xmm19, xmm12, xmm14
%assign ax_ 0
%rep 3
        %assign co 12+ax_*12
        %assign ro ax_*16
        D3      xmm8, xmm9, xmm10, 0
        D3      xmm11, xmm12, xmm13, 4
        D3      xmm17, xmm18, xmm19, 8
        D3      xmm14, xmm15, xmm16, 12
%assign ax_ ax_+1
%endrep
        vmovss  xmm0, [cam+48]
        vmulss  xmm0, xmm0, [k_ksc]
        vmovss  [Q_F], xmm0
        ; edge softness: a pixel, or how far out of focus it is
        vmovss  xmm1, [rt_one]
        vdivss  xmm2, xmm1, [Q_M+32]
        mov     rax, [lane_ptr]
        vdivss  xmm3, xmm1, [rax+L_fdist*4]
        vsubss  xmm2, xmm2, xmm3
        vandps  xmm2, xmm2, [k_abs]
        vmulss  xmm2, xmm2, [rax+L_aper*4]
        vmulss  xmm2, xmm2, xmm0
        vmaxss  xmm2, xmm2, xmm1
        vmovss  [Q_BL], xmm2
        ; how opaque a soft bird can be: its area over the blur's
        vmovss  xmm3, [k_amp4]
        vmovss  [Q_AMP], xmm3
        ; the body faces us: an axis across the picture of f
        vmovss  xmm0, [Q_M+4]
        vmovss  xmm1, [Q_M+20]
        vmovss  xmm4, [Q_M+36]
        vdivss  xmm5, xmm4, [Q_M+32]            ; perspective: f's screen direction
        vfnmadd231ss xmm0, xmm5, [Q_M]
        vfnmadd231ss xmm1, xmm5, [Q_M+16]
        vmulss  xmm2, xmm0, xmm0
        vfmadd231ss xmm2, xmm1, xmm1
        vaddss  xmm2, xmm2, [k_eps]
        vsqrtss xmm2, xmm2, xmm2
        vdivss  xmm0, xmm0, xmm2
        vdivss  xmm1, xmm1, xmm2
        vmovss  [Q_BH], xmm0
        vxorps  xmm3, xmm3, xmm3
        vsubss  xmm1, xmm3, xmm1
        vmovss  [Q_BW], xmm1
        mov     r12d, 4                         ; instants
.inst:  vcvtsi2ss xmm0, xmm0, r12d
        vsubss  xmm0, xmm0, [k_2p5]
        vmulss  xmm0, xmm0, [k_sub]             ; -.19 .. .19 of a frame
        vmulss  xmm1, xmm0, [Q_MX]
        vmovss  [Q_OX], xmm1
        vmulss  xmm1, xmm0, [Q_MY]
        vmovss  [Q_OY], xmm1
        vmulss  xmm0, xmm0, [k_wb]
        vaddss  xmm0, xmm0, [Q_PH]
        vbroadcastss zmm0, xmm0
        vmovss  xmm1, [nb_lag]
        vpxord  zmm2, zmm2, zmm2
        vsubss  xmm2, xmm2, xmm1
        vinsertps xmm2, xmm2, xmm2, 0x11        ; (0, -lag): lane 0 inner, lane 1 outer
        vpxord  xmm3, xmm3, xmm3
        vunpcklps xmm2, xmm3, xmm2
        vaddps  xmm0, xmm0, xmm2
        vmulk   zmm0, zmm0, 6.2831853
        call    vsin
        vbroadcastss zmm1, [Q_FL]
        vmulps  zmm0, zmm0, zmm1
        vaddk   zmm0, zmm0, 0.10
        call    vsincos
        vmovss  [Q_S1], xmm0
        vextractps [Q_S2], xmm0, 1
        vmovss  [Q_C1], xmm1
        vextractps [Q_C2], xmm1, 1
        ; ---- body
        xor     r8d, r8d
        lea     r13, [nb_body]
.bv:    vmovss  xmm0, [r13+r8*8]
        vmulss  xmm0, xmm0, [Q_SC]
        vmovss  xmm3, [r13+r8*8+4]
        vmulss  xmm3, xmm3, [Q_SC]
        vxorps  xmm1, xmm1, xmm1
        vxorps  xmm2, xmm2, xmm2
        call    nb_vtx
        inc     r8d
        cmp     r8d, 13
        jb      .bv
        call    nb_fill
        ; ---- wings
        mov     dword [Q_SD], 0x3f800000
        mov     r13d, 2
.wing:  xor     r8d, r8d
%macro WV 4                             ; f, inner span, outer span ; sweep takes the outer wing back
        vmovss  xmm0, [%%f]
        vmovss  xmm4, [%%o]
        vmulss  xmm5, xmm4, [Q_SWP]
        vfnmadd231ss xmm0, xmm5, [k_1p0]
        vsubss  xmm4, xmm4, xmm5
        vaddss  xmm4, xmm4, xmm5
        vmovss  xmm5, [%%i]
        vmovss  xmm6, [rt_one]
        vfnmadd231ss xmm6, xmm6, [Q_SWP]
        vmaxss  xmm6, xmm6, [k_p3]
        vmulss  xmm4, xmm4, xmm6
        vmulss  xmm1, xmm5, [Q_C1]
        vfmadd231ss xmm1, xmm4, [Q_C2]
        vmulss  xmm2, xmm5, [Q_S1]
        vfmadd231ss xmm2, xmm4, [Q_S2]
        vmulss  xmm0, xmm0, [Q_SC]
        vmulss  xmm1, xmm1, [Q_SC]
        vmulss  xmm1, xmm1, [Q_SD]
        vmulss  xmm2, xmm2, [Q_SC]
        vxorps  xmm3, xmm3, xmm3
        call    nb_vtx
        inc     r8d
        [section .rodata]
        align 4
%%f:    dd %1
%%i:    dd %2
%%o:    dd %3
        __?SECT?__
%endmacro
        WV      0.046, 0.010, 0.0, 0            ; arm: narrow, swept forward to the wrist
        WV      0.062, 0.050, 0.0, 0
        WV      0.066, 0.078, 0.0, 0
        WV      0.012, 0.080, 0.0, 0
        WV      -0.020, 0.050, 0.0, 0
        WV      -0.026, 0.010, 0.0, 0
        call    nb_fill
        xor     r8d, r8d
        WV      0.066, 0.078, 0.0, 0            ; hand: a blade, drawn back to a point
        WV      0.052, 0.078, 0.050, 0
        WV      -0.004, 0.078, 0.128, 0
        WV      -0.010, 0.078, 0.126, 0
        WV      0.006, 0.078, 0.060, 0
        WV      0.010, 0.078, 0.004, 0
        call    nb_fill
        mov     dword [Q_SD], 0xbf800000
        dec     r13d
        jnz     .wing
        dec     r12d
        jnz     .inst
        mov     rsp, rbp
        pop     rbp
        pop     r13
        pop     r12
        pop     rbx
        ret
%define QC      8                       ; the callee sees one return address more
nb_vtx: ; (f xmm0, s xmm1, n xmm2, body width xmm3) -> polygon vertex r8
%assign rw 0
%rep 3
        %assign ro rw*16
        %assign rt 4+rw
        vmovss  xmm%[rt], [Q_M+QC+ro]
        vfmadd231ss xmm%[rt], xmm0, [Q_M+QC+ro+4]
        vfmadd231ss xmm%[rt], xmm1, [Q_M+QC+ro+8]
        vfmadd231ss xmm%[rt], xmm2, [Q_M+QC+ro+12]
%assign rw rw+1
%endrep
        vfmadd231ss xmm4, xmm3, [Q_BW+QC]
        vfmadd231ss xmm5, xmm3, [Q_BH+QC]
        vmaxss  xmm6, xmm6, [k_p3]
        vmovss  xmm7, [Q_F+QC]
        vdivss  xmm7, xmm7, xmm6
        vmulss  xmm4, xmm4, xmm7
        vaddss  xmm4, xmm4, [rt_w2]
        vaddss  xmm4, xmm4, [Q_OX+QC]
        vmulss  xmm5, xmm5, xmm7
        vmovss  xmm6, [rt_h2]
        vsubss  xmm6, xmm6, xmm5
        vaddss  xmm6, xmm6, [Q_OY+QC]
        vmovss  [Q_POLY+QC+r8*8], xmm4
        vmovss  [Q_POLY+QC+r8*8+4], xmm6
        ret
nb_fill: ; r8 = vertices; convex-ish polygon, coverage from the nearest edge
        push    rbx
        push    r12
        push    r13
%undef QC
%define QC      32
        ; signed area
        vxorps  xmm0, xmm0, xmm0
        lea     eax, [r8d-1]
        xor     ecx, ecx
        vmovss  xmm10, [Q_POLY+QC]
        vmovaps xmm11, xmm10
        vmovss  xmm12, [Q_POLY+QC+4]
        vmovaps xmm13, xmm12
.a:     vmovss  xmm1, [Q_POLY+QC+rax*8]
        vmovss  xmm2, [Q_POLY+QC+rax*8+4]
        vmovss  xmm3, [Q_POLY+QC+rcx*8]
        vmovss  xmm4, [Q_POLY+QC+rcx*8+4]
        vfmadd231ss xmm0, xmm1, xmm4
        vfnmadd231ss xmm0, xmm3, xmm2
        vminss  xmm10, xmm10, xmm3
        vmaxss  xmm11, xmm11, xmm3
        vminss  xmm12, xmm12, xmm4
        vmaxss  xmm13, xmm13, xmm4
        mov     eax, ecx
        inc     ecx
        cmp     ecx, r8d
        jb      .a
        vandps  xmm20, xmm0, [k_sign]           ; orientation
        vmovss  xmm21, [rt_one]
        vorps   xmm20, xmm20, xmm21
        lea     eax, [r8d-1]
        xor     ecx, ecx
.ed:    vmovss  xmm1, [Q_POLY+QC+rax*8]
        vmovss  xmm2, [Q_POLY+QC+rax*8+4]
        vmovss  xmm3, [Q_POLY+QC+rcx*8]
        vmovss  xmm4, [Q_POLY+QC+rcx*8+4]
        vsubss  xmm5, xmm3, xmm1
        vsubss  xmm6, xmm4, xmm2
        vmulss  xmm7, xmm5, xmm5
        vfmadd231ss xmm7, xmm6, xmm6
        vaddss  xmm7, xmm7, [k_eps]
        vsqrtss xmm7, xmm7, xmm7
        vdivss  xmm7, xmm20, xmm7
        vmulss  xmm5, xmm5, xmm7                ; inside is to the left
        vmulss  xmm6, xmm6, xmm7
        vxorps  xmm8, xmm8, xmm8
        vsubss  xmm6, xmm8, xmm6                ; normal (-dy, dx)
        lea     edx, [rcx*3]
        vmovss  [Q_EDGE+QC+rdx*4], xmm6
        vmovss  [Q_EDGE+QC+rdx*4+4], xmm5
        vmulss  xmm7, xmm6, xmm1
        vfmadd231ss xmm7, xmm5, xmm2
        vsubss  xmm7, xmm8, xmm7
        vmovss  [Q_EDGE+QC+rdx*4+8], xmm7
        mov     eax, ecx
        inc     ecx
        cmp     ecx, r8d
        jb      .ed
        ; ---- box
        vmovss  xmm0, [Q_BL+QC]
        vsubss  xmm10, xmm10, xmm0
        vaddss  xmm11, xmm11, xmm0
        vsubss  xmm12, xmm12, xmm0
        vaddss  xmm13, xmm13, xmm0
        vcvtss2si esi, xmm10
        vcvtss2si edi, xmm11
        vcvtss2si ecx, xmm12
        vcvtss2si edx, xmm13
        cmp     esi, -16
        jge     .k1
        mov     esi, -16
.k1:    cmp     edi, W+15
        jle     .k2
        mov     edi, W+15
.k2:    cmp     ecx, -TTOP+1
        jge     .k3
        mov     ecx, -TTOP+1
.k3:    cmp     edx, H-1
        jle     .k4
        mov     edx, H-1
.k4:    cmp     esi, edi
        jg      .out
        cmp     ecx, edx
        jg      .out
        vbroadcastss zmm16, [Q_BL+QC]
        vmovk   zmm17, 1.0
        vdivps  zmm16, zmm17, zmm16
        vbroadcastss zmm18, [Q_AMP+QC]
        vbroadcastss zmm19, [Q_HZ+QC]
        vmulps  zmm19, zmm19, zmm18
.y:     lea     eax, [ecx+TTOP]
        imul    rax, rax, TW
        lea     rax, [r14+rax*4+TPAD*4]
        vcvtsi2ss xmm1, xmm1, ecx
        vbroadcastss zmm1, xmm1
        mov     r9d, esi
.x:     vpbroadcastd zmm0, r9d
        vpaddd  zmm0, zmm0, [rt_iotai]
        vcvtdq2ps zmm0, zmm0
        vmovk   zmm2, 1.0e9
        mov     r10d, r8d
        lea     r11, [Q_EDGE+QC]
.e:     vbroadcastss zmm3, [r11+8]
        vfmadd231ps zmm3, zmm0, [r11]{1to16}
        vfmadd231ps zmm3, zmm1, [r11+4]{1to16}
        vminps  zmm2, zmm2, zmm3
        add     r11, 12
        dec     r10d
        jnz     .e
        vmulps  zmm2, zmm2, zmm16
        vaddk   zmm2, zmm2, 0.5
        vsat    zmm2
        mov     r10d, edi                       ; never past the box
        sub     r10d, r9d
        inc     r10d
        mov     r11d, 0xffff
        cmp     r10d, 16
        jge     .m
        bzhi    r11d, r11d, r10d
.m:     kmovw   k1, r11d
        movsxd  r10, r9d
        vmovups zmm3, [rax+r10*4]
        vfmadd231ps zmm3{k1}, zmm2, zmm18
        vmovups [rax+r10*4]{k1}, zmm3
        vmovups zmm3, [rax+r10*4+TW*TH*4]
        vfmadd231ps zmm3{k1}, zmm2, zmm19
        vmovups [rax+r10*4+TW*TH*4]{k1}, zmm3
        add     r9d, 16
        cmp     r9d, edi
        jle     .x
        inc     ecx
        cmp     ecx, edx
        jle     .y
.out:   pop     r13
        pop     r12
        pop     rbx
        ret
        section .rodata
        align 16
k_dt:   dd 0.0333333
k_m7:   dd -0.7
        align 16
k_abs:  dd 0x7fffffff,0x7fffffff,0x7fffffff,0x7fffffff
k_sign: dd 0x80000000,0x80000000,0x80000000,0x80000000
k_amp4: dd 2.2
k_2p5:  dd 2.5
k_sub:  dd 0.09
k_wb:   dd 0.17
k_p3:   dd 0.3
        section .text

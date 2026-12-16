; ice.asm - film IV of None of Them Knows. A snow crystal grown by one local rule in the weather of a six-voice round.
;
; The rule (Gravner & Griffeath 2008) runs on the whole hexagonal lattice: no symmetry is imposed anywhere, nothing in this
; file knows that a snowflake has six arms. They match because they stand in the same air.
        %include "lib/rt.inc"
        %include "ice/build/lanes.inc"
%define N       1536
%define C0      768
%define NN      (N*N)
%define PLANE   (NN*4)
%define PSC     6000.0                  ; packed thickness units
%define CKEVERY 200
%define BANDS 36

        section .bss
        alignb 64
pD:     resq 1
pDn:    resq 1
pB:     resq 1
pC:     resq 1
pT:     resq 1
pH:     resq 1
pP:     resq 1
pARM:   resq 1
pBASE:  resq 1
        alignb 64
ck_hdr:                                 ; saved with the state
simR:   resd 1
simAcc: resd 1
simPar: resd 1
        resd 13
simL:   resd 1
nchunk: resd 1
dispR:  resd 1
        alignb 64
s_rho:  resd 1
s_irho: resd 1
s_k1:   resd 1
s_k:    resd 1
s_be1:  resd 1
s_be:   resd 1
s_al:   resd 1
s_th:   resd 1
s_mu:   resd 1
s_mu1:  resd 1
s_ga:   resd 1
s_ga1:  resd 1
s_T:    resd 1
s_ring: resd 1
        alignb 64
%define CHR 32
%define LCAP 3200
lcnt:   resd 64
lst:    resd LCAP*64
        alignb 64
%define BCAP 65536
tb:     resd BCAP*16
tc:     resd BCAP*16
td:     resd BCAP*16
tk:     resw BCAP
        alignb 64
tauT:   resd 16
ampT:   resd 16
; per-frame picture constants
%macro FV 1-*
%rep %0
%1:     resd 1
%rotate 1
%endrep
%endmacro
        alignb 64
        FV c_cx,c_cy,c_ca,c_sa,c_kx,c_ky,c_uc,c_us,c_px,c_fp
        FV e_kx,e_ky,e_kr,e_kg,e_kb,e_wx,e_wy,e_wr,e_wg,e_wb,e_br,e_bg,e_bb,e_sr,e_sg,e_sb
        FV c_film,c_mist,c_key,c_warm,c_ringl,c_dof,c_dscl

        section .rodata
        align 4
simmax: dd C0-20
rt1080: dd 1080.0
hdim:   dd H
seedxy: dd 0

        section .text
; ================================================================================ growth
sim_step:                                       ; one tick of the lattice
        mov     eax, [simR]
        mov     ecx, eax
        shr     ecx, 2
        lea     eax, [eax+ecx+50]
        cmp     eax, C0-20
        jle     .l
        mov     eax, C0-20
.l:     mov     [simL], eax
        lea     eax, [eax*2+1+CHR-1]
        shr     eax, 5
        mov     [nchunk], eax
        cmp     dword [simL], 130               ; a small crystal is quicker on one core than waking the other
        jg      .par
        push    qword [rt_nthreads]
        mov     dword [rt_nthreads], 1
        PFOR    sim_rows, [nchunk]
        pop     rax
        mov     [rt_nthreads], eax
        jmp     .bd
.par:   PFOR    sim_rows, [nchunk]
.bd:    push    rbx
        push    rbp
        call    sim_edge
        pop     rbp
        pop     rbx
        mov     rax, [pD]
        xchg    rax, [pDn]
        mov     [pD], rax
        xor     dword [simPar], 1
        ret

; vapour diffuses; ice (d = -1) reflects it. Vectors that touch the ice go on a list.
sim_rows:
        mov     r15, rdi
        imul    r14, rdi, LCAP*4
        lea     rax, [lst]
        add     r14, rax                        ; list out
        xor     r11d, r11d
        mov     r12d, edi
        shl     r12d, 5
        mov     r8d, [simL]
        lea     r13d, [r12d+CHR]
        lea     eax, [r8d*2+1]
        cmp     r13d, eax
        cmovg   r13d, eax
        neg     r8d
        add     r12d, r8d                       ; j from the centre
        add     r13d, r8d
        neg     r8d
        vmovk   zmm30, -1.0
        vmovk   zmm31, 0.142857142857
.row:   cmp     r12d, r13d
        jge     .done
        mov     ebx, C0
        sub     ebx, r8d
        mov     ecx, C0
        add     ecx, r8d
        test    r12d, r12d
        js      .neg
        sub     ecx, r12d
        jmp     .go
.neg:   sub     ebx, r12d
.go:    and     ebx, -16
        lea     r9d, [r12d+C0]
        imul    r9d, r9d, N                     ; row index
        movsxd  rax, r9d
        mov     rsi, [pD]
        lea     rsi, [rsi+rax*4]
        mov     rdi, [pDn]
        lea     rdi, [rdi+rax*4]
.x:     vmovaps zmm0, [rsi+rbx*4]
        vpmovd2m k1, zmm0
        kortestw k1, k1
        jc      .full
        vmovaps zmm1, zmm0
        kxorw   k3, k3, k3
%macro SNB 1
        vmovups zmm2, [rsi+rbx*4+(%1)*4]
        vpmovd2m k2, zmm2
        korw    k3, k3, k2
        vmovaps zmm2{k2}, zmm0
        vaddps  zmm1, zmm1, zmm2
%endmacro
        SNB     1
        SNB     -1
        SNB     N
        SNB     -N
        SNB     1-N
        SNB     N-1
        vmulps  zmm1, zmm1, zmm31
        vmovaps zmm1{k1}, zmm30
        vmovaps [rdi+rbx*4], zmm1
        kandnw  k3, k1, k3
        kortestw k3, k3
        jz      .nx
        lea     eax, [r9d+ebx]
        mov     [r14+r11*4], eax
        inc     r11d
.nx:    add     ebx, 16
        cmp     ebx, ecx
        jle     .x
        inc     r12d
        jmp     .row
.full:  vmovaps [rdi+rbx*4], zmm0
        jmp     .nx
.done:  lea     rax, [lcnt]
        mov     [rax+r15*4], r11d
        ret

; freezing, attachment, melting at the edge. Two passes, so that every cell answers the same moment.
sim_edge:
        vbroadcastss zmm17, [s_rho]
        vbroadcastss zmm18, [s_k1]
        vbroadcastss zmm19, [s_k]
        vbroadcastss zmm20, [s_be1]
        vbroadcastss zmm21, [s_be]
        vbroadcastss zmm22, [s_al]
        vbroadcastss zmm23, [s_th]
        vbroadcastss zmm24, [s_mu]
        vbroadcastss zmm25, [s_mu1]
        vbroadcastss zmm26, [s_ga]
        vbroadcastss zmm27, [s_ga1]
        vbroadcastss zmm28, [s_irho]
        vbroadcastss zmm31, [s_ring]
        vmovk   zmm16, 1.0
        vmovk   zmm30, -1.0
        vpxord  zmm29, zmm29, zmm29
        mov     r8, [pDn]
        mov     r9, [pB]
        mov     r10, [pC]
        lea     r12, [tb]
        lea     r13, [tc]
        lea     r14, [td]
        lea     r15, [tk]
        xor     r11d, r11d                      ; running entry
        xor     ebx, ebx                        ; chunk
.ch:    cmp     ebx, [nchunk]
        jge     .second
        lea     rax, [lcnt]
        mov     ebp, [rax+rbx*4]
        imul    rsi, rbx, LCAP*4
        lea     rax, [lst]
        add     rsi, rax
        test    ebp, ebp
        jz      .chn
.e:     mov     eax, [rsi]
        add     rsi, 4
        lea     rdi, [r8+rax*4]
        vmovaps zmm0, [rdi]
        vpmovd2m k1, zmm0
        vpxord  zmm1, zmm1, zmm1
        vmaxps  zmm2, zmm0, zmm29
%macro ENB 1
        vmovups zmm3, [rdi+(%1)*4]
        vpmovd2m k2, zmm3
        vaddps  zmm1{k2}, zmm1, zmm16
        knotw   k3, k2
        vaddps  zmm2{k3}, zmm2, zmm3
%endmacro
        ENB     1
        ENB     -1
        ENB     N
        ENB     -N
        ENB     1-N
        ENB     N-1
        vcmpk   k4, zmm1, gt, 0.5
        kandnw  k4, k1, k4                      ; vapour cells that touch ice
        vmovaps zmm4, [r9+rax*4]                ; b
        vmovaps zmm5, [r10+rax*4]               ; c
        vmulps  zmm6, zmm0, zmm17
        vmovaps zmm7, zmm4
        vfmadd231ps zmm7, zmm6, zmm18
        vmovaps zmm8, zmm5
        vfmadd231ps zmm8, zmm6, zmm19
        vpbroadcastd zmm9, eax                  ; a grain of difference between places
        vpaddd  zmm9, zmm9, [rt_iotai]
        vpmulk  zmm9, zmm9, 0x9e3779b1
        vpsrld  zmm10, zmm9, 15
        vpxord  zmm9, zmm9, zmm10
        vpmulk  zmm9, zmm9, 0x85ebca6b
        vpsrld  zmm9, zmm9, 8
        vcvtdq2ps zmm9, zmm9
        vmulk   zmm9, zmm9, 3.5762787e-11       ; .0006 / 2^24
        vaddk   zmm9, zmm9, 0.9997
        vmulps  zmm10, zmm7, zmm9
        vmovaps zmm11, zmm21
        vcmpk   k5, zmm1, lt, 1.5
        vmovaps zmm11{k5}, zmm20
        vcmpk   k5, zmm1, lt, 2.5
        vcmpps  k6{k5}, zmm10, zmm11, 13        ; one or two frozen neighbours: enough water, or not yet
        vcmpk   k7, zmm1, gt, 3.5
        korw    k5, k5, k7
        knotw   k5, k5                          ; exactly three
        korw    k6, k6, k7                      ; four or more: a notch always fills
        vcmpps  k7{k5}, zmm10, zmm16, 13
        korw    k6, k6, k7
        vcmpps  k7{k5}, zmm2, zmm23, 1
        vcmpps  k7{k7}, zmm10, zmm22, 13
        korw    k6, k6, k7
        kandw   k6, k6, k4
        vmulps  zmm11, zmm8, zmm26
        vfmadd231ps zmm11, zmm7, zmm24
        vmulps  zmm11, zmm11, zmm28             ; melted back to vapour
        vmulps  zmm12, zmm7, zmm25
        vmulps  zmm13, zmm8, zmm27
        vaddps  zmm13{k6}, zmm8, zmm7
        vaddps  zmm13{k6}, zmm13, zmm31         ; the terrace of the note that is sounding
        vmovaps zmm12{k6}, zmm29
        vmovaps zmm11{k6}, zmm30
        vmovaps zmm4{k4}, zmm12
        vmovaps zmm5{k4}, zmm13
        vmovaps zmm0{k4}, zmm11
        mov     eax, r11d
        shl     rax, 6
        vmovaps [r12+rax], zmm4
        vmovaps [r13+rax], zmm5
        vmovaps [r14+rax], zmm0
        kmovw   [r15+r11*2], k6
        inc     r11d
        dec     ebp
        jnz     .e
.chn:   inc     ebx
        jmp     .ch
.second:
        vbroadcastss zmm20, [s_T]
        vpbroadcastd zmm21, [simR]
        mov     rbp, [pT]
        xor     r11d, r11d
        xor     ebx, ebx
.ch2:   cmp     ebx, [nchunk]
        jge     .out
        lea     rax, [lcnt]
        mov     ecx, [rax+rbx*4]
        imul    rsi, rbx, LCAP*4
        lea     rax, [lst]
        add     rsi, rax
        test    ecx, ecx
        jz      .ch2n
.e2:    mov     edi, [rsi]
        add     rsi, 4
        mov     eax, r11d
        shl     rax, 6
        vmovaps zmm0, [r12+rax]
        vmovaps [r9+rdi*4], zmm0
        vmovaps zmm0, [r13+rax]
        vmovaps [r10+rdi*4], zmm0
        vmovaps zmm0, [r14+rax]
        vmovaps [r8+rdi*4], zmm0
        kmovw   k1, [r15+r11*2]
        kortestw k1, k1
        jz      .no
        vmovaps [rbp+rdi*4]{k1}, zmm20
        mov     eax, edi                        ; how far out: max |i| |j| |i+j|
        xor     edx, edx
        mov     r14d, N
        div     r14d
        lea     r14, [td]
        sub     eax, C0
        sub     edx, C0
        vpbroadcastd zmm1, eax
        vpbroadcastd zmm2, edx
        vpaddd  zmm2, zmm2, [rt_iotai]
        vpaddd  zmm3, zmm1, zmm2
        vpabsd  zmm1, zmm1
        vpabsd  zmm2, zmm2
        vpabsd  zmm3, zmm3
        vpmaxsd zmm1, zmm1, zmm2
        vpmaxsd zmm1, zmm1, zmm3
        vpmaxsd zmm21{k1}, zmm21, zmm1
.no:    inc     r11d
        dec     ecx
        jnz     .e2
.ch2n:  inc     ebx
        jmp     .ch2
.out:   vextracti64x4 ymm1, zmm21, 1
        vpmaxsd ymm1, ymm1, ymm21
        vextracti128 xmm2, ymm1, 1
        vpmaxsd xmm1, xmm1, xmm2
        vpshufd xmm2, xmm1, 0x4e
        vpmaxsd xmm1, xmm1, xmm2
        vpshufd xmm2, xmm1, 0xb1
        vpmaxsd xmm1, xmm1, xmm2
        vmovd   [simR], xmm1
        ret

; what the eye gets: thickness that settles over a few frames (matter arrives, it does not pop), and each voice's light
disp_rows:
        mov     r12d, [dispR]
        mov     eax, edi
        sub     eax, r12d                       ; j from the centre
        mov     ebx, C0
        sub     ebx, r12d
        mov     ecx, C0
        add     ecx, r12d
        test    eax, eax
        js      .neg
        sub     ecx, eax
        jmp     .go
.neg:   sub     ebx, eax
.go:    and     ebx, -16
        add     eax, C0
        imul    eax, eax, N
        cdqe
        mov     r8, [pD]
        lea     r8, [r8+rax*4]
        mov     r9, [pB]
        lea     r9, [r9+rax*4]
        mov     r10, [pC]
        lea     r10, [r10+rax*4]
        mov     r12, [pH]
        lea     r12, [r12+rax*4]
        mov     r11, [pT]
        lea     r11, [r11+rax*4]
        mov     r13, [pP]
        lea     r13, [r13+rax*4]
        vcvtsi2ss xmm0, xmm0, dword [frame]
        vbroadcastss zmm20, xmm0
        mov     eax, 0xffff
        vpbroadcastd zmm21, eax
.x:     vmovaps zmm0, [r8+rbx*4]
        vpmovd2m k1, zmm0
        vmovaps zmm0, [r9+rbx*4]
        vmulk   zmm0, zmm0, 0.42                ; water waiting on the edge is already a little visible
        vmovaps zmm1, [r12+rbx*4]
        ; young ice is not finished: its molecules still wander, and the cell-sized bumps melt into smooth ridges
        vmovaps zmm3, [r10+rbx*4]
        vmovaps zmm4, [r11+rbx*4]
        vsubps  zmm4, zmm20, zmm4
        vcmpk   k2{k1}, zmm4, lt, 12.0
        kortestw k2, k2
        jz      .old
        vpandd  zmm4, zmm21, [r13+rbx*4]
        vcvtdq2ps zmm4, zmm4
        vmulk   zmm4, zmm4, 1.6666666667e-4
        vcmpk   k2{k2}, zmm4, gt, 0.8
        vsubps  zmm4, zmm4, zmm1
        opk3    vfmadd231ps, zmm3{k2}, zmm4, 0.20
        vmovaps [r10+rbx*4], zmm3
.old:   vmovaps zmm0{k1}, zmm3
        vsubps  zmm0, zmm0, zmm1
        vma231k zmm1, zmm0, 0.16
        vmovaps [r12+rbx*4], zmm1
        add     ebx, 16
        cmp     ebx, ecx
        jle     .x
        ret
; molecules wander over the surface and even it out: each place shows the mean of itself and its frozen neighbours
pack_rows:
        mov     r12d, [dispR]
        mov     eax, edi
        sub     eax, r12d
        mov     ebx, C0
        sub     ebx, r12d
        mov     ecx, C0
        add     ecx, r12d
        test    eax, eax
        js      .neg
        sub     ecx, eax
        jmp     .go
.neg:   sub     ebx, eax
.go:    and     ebx, -16
        add     eax, C0
        imul    eax, eax, N
        cdqe
        mov     r8, [pD]
        lea     r8, [r8+rax*4]
        mov     r11, [pT]
        lea     r11, [r11+rax*4]
        mov     r12, [pH]
        lea     r12, [r12+rax*4]
        mov     r13, [pP]
        lea     r13, [r13+rax*4]
        mov     r14, [pARM]
        lea     r14, [r14+rax*4]
        vmovaps zmm20, [tauT]
        vmovaps zmm21, [ampT]
        LANE    zmm22, L_front
        LANE    zmm23, L_flash
.x:     vmovaps zmm0, [r8+rbx*4]
        vpmovd2m k1, zmm0
        vmovaps zmm0, [r12+rbx*4]
        vmovaps zmm1, zmm0
%macro HNB 1
        vmovups zmm2, [r12+rbx*4+(%1)*4]
        vcmpk   k2, zmm2, lt, 0.95
        vmovaps zmm2{k2}, zmm0
        vaddps  zmm1, zmm1, zmm2
%endmacro
        HNB     1
        HNB     -1
        HNB     N
        HNB     -N
        HNB     1-N
        HNB     N-1
        vmulk   zmm1, zmm1, 0.142857142857
        vmovaps zmm1{k1}{z}, zmm1
        knotw   k2, k1
        vmovaps zmm1{k2}, zmm0
        vmulk   zmm1, zmm1, PSC
        vmink   zmm1, zmm1, 65000.0
        vcvtps2dq zmm1, zmm1
        kortestw k1, k1
        jz      .nog
        vmovaps zmm2, [r14+rbx*4]
        vfloor  zmm3, zmm2
        vsubps  zmm2, zmm2, zmm3                ; share of this arm
        vcvtps2dq zmm3, zmm3
        vpermps zmm4, zmm3, zmm20
        vpermps zmm5, zmm3, zmm21
        vmovaps zmm6, [r11+rbx*4]
        vsubps  zmm4, zmm6, zmm4
        vmulk   zmm4, zmm4, 0.034
        vfmadd213ps zmm4, zmm4, [rt_one]{1to16}
        vmulps  zmm4, zmm4, zmm4
        vdivps  zmm4, zmm5, zmm4
        vmulps  zmm4, zmm4, zmm2
        vsubps  zmm5, zmm22, zmm6               ; the one chord: a front that runs from the seed to every tip
        vmulk   zmm5, zmm5, 0.0028
        vsat    zmm5
        vmulps  zmm5, zmm5, zmm23
        vaddps  zmm4, zmm4, zmm5
        vmulk   zmm4, zmm4, 16000.0
        vmink   zmm4, zmm4, 65000.0
        vmaxk   zmm4, zmm4, 0.0
        vcvtps2dq zmm4{k1}{z}, zmm4
        vpslld  zmm4, zmm4, 16
        vpord   zmm1, zmm1, zmm4
.nog:   vmovdqa32 [r13+rbx*4], zmm1
        add     ebx, 16
        cmp     ebx, ecx
        jle     .x
        ret

film_step:
        push    rbx
        call    ck_save
        call    weather_set
        jmp     .go
weather_set:                                    ; this frame's air; keeps rax
        mov     r8, [lane_ptr]
        vmovss  xmm1, [rt_one]
%macro SP 2
        vmovss  xmm0, [r8+(%1)*4]
        vmovss  [%2], xmm0
%endmacro
        SP      L_rho, s_rho
        vdivss  xmm2, xmm1, xmm0
        vmovss  [s_irho], xmm2
        vmovss  xmm3, [r8+L_theta*4]
        vmulss  xmm3, xmm3, xmm2
        vmovss  [s_th], xmm3
        SP      L_kappa, s_k
        vsubss  xmm0, xmm1, xmm0
        vmovss  [s_k1], xmm0
        SP      L_beta, s_be
        vmulss  xmm0, xmm0, [r8+L_tip*4]
        vmovss  [s_be1], xmm0
        SP      L_alpha, s_al
        SP      L_mu, s_mu
        vsubss  xmm0, xmm1, xmm0
        vmovss  [s_mu1], xmm0
        SP      L_gamma, s_ga
        vsubss  xmm0, xmm1, xmm0
        vmovss  [s_ga1], xmm0
        SP      L_ring, s_ring
        vcvtsi2ss xmm0, xmm0, dword [frame]
        vmovss  [s_T], xmm0
        ret
film_step.go:
        mov     r8, [lane_ptr]
        vmovss  xmm0, [simAcc]
        vaddss  xmm0, xmm0, [r8+L_steps*4]
        vcvttss2si ebx, xmm0
        vcvtsi2ss xmm1, xmm1, ebx
        vsubss  xmm0, xmm0, xmm1
        vmovss  [simAcc], xmm0
.s:     test    ebx, ebx
        jz      .d
        call    sim_step
        dec     ebx
        jmp     .s
.d:     mov     r8, [lane_ptr]
        vmovups ymm0, [r8+L_tau0*4]
        vmovups [tauT], ymm0
        vmovups ymm0, [r8+L_amp0*4]
        vmovups [ampT], ymm0
        mov     eax, [simR]
        add     eax, 5
        mov     [dispR], eax
        lea     eax, [eax*2+1]
        push    rax
        PFOR    disp_rows, eax
        pop     rax
        PFOR    pack_rows, eax
        pop     rbx
        ret

; ---- development only: states every 200 frames, if the directory /tmp/ice_ck exists. Without it nothing is read or written.
        section .data
ck_name: db "/tmp/ice_ck/00000", 0
ck_tmp:  db "/tmp/ice_ck/part", 0
        section .text
ck_path:                                        ; eax = frame -> ck_name
        mov     ecx, 4
        lea     rdi, [ck_name+12]
        mov     esi, 10
.l:     xor     edx, edx
        div     esi
        add     dl, '0'
        mov     [rdi+rcx], dl
        dec     ecx
        jns     .l
        ret
ck_save:
        mov     eax, [frame]
        test    eax, eax
        jz      .r
        xor     edx, edx
        mov     ecx, CKEVERY
        div     ecx
        test    edx, edx
        jnz     .r
        mov     eax, [frame]
        call    ck_path
        lea     rdi, [ck_name]
        xor     esi, esi
        mov     eax, 21                         ; access: there already?
        syscall
        test    eax, eax
        jz      .r
        lea     rdi, [ck_tmp]
        mov     esi, 0x241
        mov     edx, 0x1a4
        mov     eax, 2
        syscall
        test    eax, eax
        js      .r
        push    rbx
        push    r12
        push    r13
        mov     ebx, eax
        mov     edi, eax
        lea     rsi, [ck_hdr]
        mov     edx, 64
        mov     eax, 1
        syscall
        mov     r12, [pBASE]
        mov     r13, PLANE*6
.w:     mov     edi, ebx
        mov     rsi, r12
        mov     rdx, r13
        mov     eax, 1
        syscall
        test    rax, rax
        jle     .c
        add     r12, rax
        sub     r13, rax
        jnz     .w
.c:     mov     edi, ebx
        mov     eax, 3
        syscall
        test    r13, r13
        jnz     .bad
        lea     rdi, [ck_tmp]
        lea     rsi, [ck_name]
        mov     eax, 82
        syscall
.bad:   pop     r13
        pop     r12
        pop     rbx
.r:     ret
ck_load:
        push    rbx
        push    r12
        push    r13
        push    r14
        mov     eax, [rt_first]
        xor     edx, edx
        mov     ecx, CKEVERY
        div     ecx
        imul    r14d, eax, CKEVERY
.t:     test    r14d, r14d
        jz      .r
        mov     eax, r14d
        call    ck_path
        lea     rdi, [ck_name]
        xor     esi, esi
        mov     eax, 2
        syscall
        test    eax, eax
        jns     .got
        sub     r14d, CKEVERY
        jmp     .t
.got:   mov     ebx, eax
        mov     edi, eax
        lea     rsi, [ck_hdr]
        mov     edx, 64
        xor     eax, eax
        syscall
        mov     r12, [pBASE]
        mov     r13, PLANE*6
.rd:    mov     edi, ebx
        mov     rsi, r12
        mov     rdx, r13
        xor     eax, eax
        syscall
        test    rax, rax
        jle     rt_die
        add     r12, rax
        sub     r13, rax
        jnz     .rd
        mov     edi, ebx
        mov     eax, 3
        syscall
        test    dword [simPar], 1
        jz      .p
        mov     rax, [pD]
        xchg    rax, [pDn]
        mov     [pD], rax
.p:     mov     [frame], r14d
.r:     pop     r14
        pop     r13
        pop     r12
        pop     rbx
        ret

film_init:
        push    rbx
        mov     rdi, PLANE*8+4096
        call    rt_alloc
        mov     [pBASE], rax
        lea     rdi, [pD]
        mov     ecx, 8
.p:     mov     [rdi], rax
        add     rax, PLANE
        add     rdi, 8
        dec     ecx
        jnz     .p
        call    seed
        PFOR    arm_row, N
        call    flakes_make
        call    ck_load
        mov     dword [rt_bloom], 0x3dcccccd    ; .1
        mov     dword [rt_contrast], 0x3fa66666 ; 1.3
        mov     dword [rt_exposure], 0x3fa66666 ; 1.3
        pop     rbx
        ret
seed:   mov     rdi, [pD]                       ; still air everywhere
        mov     rcx, NN*2
        mov     eax, 0x3f800000
        rep     stosd
        mov     rdi, [pT]
        mov     rcx, NN
        mov     eax, 0x4e6e6b28                 ; 1e9
        rep     stosd
        mov     r8d, -2                         ; and a speck
.sj:    mov     r9d, -2
.si:    lea     eax, [r8+r9]
        cmp     eax, 2
        jg      .sn
        cmp     eax, -2
        jl      .sn
        lea     eax, [r8+C0]
        imul    eax, eax, N
        lea     eax, [rax+r9+C0]
        mov     rdi, [pD]
        mov     dword [rdi+rax*4], 0xbf800000
        mov     rdi, [pDn]
        mov     dword [rdi+rax*4], 0xbf800000
        mov     rdi, [pC]
        mov     dword [rdi+rax*4], 0x3f800000
        mov     rdi, [pT]
        mov     dword [rdi+rax*4], 0
.sn:    inc     r9d
        cmp     r9d, 2
        jle     .si
        inc     r8d
        cmp     r8d, 2
        jle     .sj
        mov     dword [simR], 2
        ret
; which arm a place belongs to, and how much (it fades at the border between two)
arm_row:
        mov     rax, rdi
        imul    rax, rax, N*4
        mov     r8, [pARM]
        add     r8, rax
        sub     edi, C0
        vcvtsi2ss xmm0, xmm0, edi
        vbroadcastss zmm20, xmm0
        xor     ebx, ebx
.x:     vpbroadcastd zmm0, ebx
        vpaddd  zmm0, zmm0, [rt_iotai]
        vcvtdq2ps zmm1, zmm0
        vsubk   zmm1, zmm1, 768.0
        vma231k zmm1, zmm20, 0.5
        vmulk   zmm0, zmm20, 0.8660254
        call    vatan2
        vmulk   zmm0, zmm0, 0.954929658         ; sixths of a turn
        vaddk   zmm0, zmm0, 6.0
        vrndscaleps zmm1, zmm0, 8
        vsubps  zmm2, zmm0, zmm1
        vabs    zmm2, zmm2                      ; 0 on the axis, .5 at the border
        vmovk   zmm3, 0.5
        vsubps  zmm2, zmm3, zmm2
        vmulk   zmm2, zmm2, 5.0
        vmink   zmm2, zmm2, 0.98
        vcmpk   k1, zmm1, gt, 5.5
        opk3    vsubps, zmm1{k1}, zmm1, 6.0
        vcmpk   k1, zmm1, gt, 5.5
        opk3    vsubps, zmm1{k1}, zmm1, 6.0
        vaddps  zmm1, zmm1, zmm2
        vmovaps [r8+rbx*4], zmm1
        add     ebx, 16
        cmp     ebx, N
        jb      .x
        ret
        %include "ice/look.inc"
        %include "ice/fall.inc"

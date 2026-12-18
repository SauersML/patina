; comp.inc - one film row: sky, far woods, flock, near trees; or water, which is the same picture upside down and shaking.
        section .text
%macro TOFILM 5                                 ; dir (%1 %2 %3) -> film px %4 %5 (clobbers zmm0-3)
        PROJ    zmm0, %1, %2, %3, 3, cam, 0
        PROJ    zmm1, %1, %2, %3, 6, cam, 0
        PROJ    zmm2, %1, %2, %3, 9, cam, 0
        vmaxk   zmm2, zmm2, 0.01
        vbroadcastss zmm3, [focpx]
        vdivps  zmm2, zmm3, zmm2
        vmulps  %4, zmm0, zmm2
        vaddps  %4, %4, [rt_w2]{1to16}
        vmulps  zmm1, zmm1, zmm2
        vbroadcastss %5, [rt_h2]
        vsubps  %5, %5, zmm1
%endmacro
comp_row:
        push    rbp
        mov     rbp, rsp
        sub     rsp, 1024
        and     rsp, -64
        mov     r12, rdi
        mov     r15, [lane_ptr]
        imul    rbx, rdi, W*4
        vcvtsi2ss xmm0, xmm0, edi
        vaddss  xmm0, xmm0, [rt_half]
        vmovss  xmm1, [rt_h2]
        vsubss  xmm1, xmm1, xmm0
        vdivss  xmm1, xmm1, [focpx]
        vbroadcastss zmm0, xmm1
        vmovups [rsp], zmm0                     ; Y
        xor     r14d, r14d
.x:     vpbroadcastd zmm0, r14d
        vpaddd  zmm0, zmm0, [rt_iotai]
        vcvtdq2ps zmm0, zmm0
        vaddk   zmm0, zmm0, 0.5
        vsubps  zmm0, zmm0, [rt_w2]{1to16}
        vdivps  zmm0, zmm0, [focpx]{1to16}
        vmovups zmm1, [rsp]
        RAYS                                    ; zmm20-22
        vmovaps zmm23, zmm20                    ; look-up direction, above the horizon
        vmovaps zmm24, zmm21
        vmovaps zmm25, zmm22
        vpxord  zmm26, zmm26, zmm26             ; water share
        vpxord  zmm27, zmm27, zmm27             ; dry ground share
        vmovk   zmm28, 1.0                      ; reflectance
        vcmpk   k6, zmm21, lt, -0.0004          ; below the horizon
        kmovw   [rsp+960], k6
        kortestw k6, k6
        jz      .look
        ; ================ water
        vmovk   zmm0, -0.0004
        vminps  zmm29, zmm21, zmm0
        vbroadcastss zmm1, [cam+4]
        vdivps  zmm30, zmm1, zmm29
        vneg    zmm30, zmm30                    ; metres along the ray
        vmulps  zmm16, zmm20, zmm30
        vmulps  zmm17, zmm22, zmm30             ; the spot on the ground
        vaddps  zmm16, zmm16, [cam]{1to16}
        vaddps  zmm17, zmm17, [cam+8]{1to16}
        ; still water, with cat's paws: big patches where the air just touches it
        vbroadcastss zmm19, [timev]
        vmulk   zmm0, zmm16, 0.021
        vmulk   zmm1, zmm17, 0.0075
        vma231k zmm1, zmm19, 0.03
        mov     eax, 3
        call    f2
        VB      zmm1, L_paw
        vaddps  zmm0, zmm0, zmm1
        vmulk   zmm0, zmm0, 3.0
        vsat    zmm0
        vma132k zmm0, zmm0, 0.9
        vmovups [rsp+64], zmm0                  ; roughness (x1.9 where ruffled)
        vmulk   zmm0, zmm16, 1.3
        vmulk   zmm1, zmm17, 0.62
        vma231k zmm1, zmm19, 0.35
        vma231k zmm0, zmm19, 0.12
        mov     eax, 4
        call    f2
        vmovaps zmm18, zmm0
        vmulk   zmm0, zmm16, 1.1
        vaddk   zmm0, zmm0, 40.0
        vmulk   zmm1, zmm17, 0.50
        vma231k zmm1, zmm19, -0.29
        mov     eax, 4
        call    f2
        vmovups zmm1, [rsp+64]
        vaddk   zmm1, zmm1, 0.25
        VB      zmm2, L_rip
        vmulps  zmm1, zmm1, zmm2
        vabs    zmm2, zmm21                     ; toward the shore the ripples are smaller than the film can hold: they become a sheen
        vmulk   zmm2, zmm2, 7.0
        vaddk   zmm2, zmm2, 0.12
        vmink   zmm2, zmm2, 1.0
        vmulps  zmm1, zmm1, zmm2
        vbroadcastss zmm2, [focpx]              ; ... and wherever a pixel covers more than a ripple
        vabs    zmm3, zmm29
        vmulps  zmm2, zmm2, zmm3
        vdivps  zmm2, zmm30, zmm2
        vmulk   zmm2, zmm2, 1.6
        vmulps  zmm2, zmm2, zmm2
        vaddk   zmm2, zmm2, 1.0
        vrcp14ps zmm2, zmm2
        vmaxk   zmm2, zmm2, 0.10
        vmulps  zmm1, zmm1, zmm2
        vfmadd231ps zmm23, zmm0, zmm1
        vmulk   zmm18, zmm18, 2.2
        vabs    zmm24, zmm21
        vfmadd231ps zmm24, zmm18, zmm1
        vmaxk   zmm24, zmm24, 0.0002
        ; drowned fields: tongues of dry ground, long in the view
        vmulk   zmm0, zmm16, 0.0105
        vmulk   zmm1, zmm17, 0.0150
        vaddk   zmm0, zmm0, 5.2
        mov     eax, 5
        call    f2
        VB      zmm1, L_dry
        vaddps  zmm0, zmm0, zmm1
        vmulk   zmm0, zmm0, 16.0
        vsat    zmm0
        vmulk   zmm1, zmm30, 0.02               ; none close by: the water at our feet is whole
        vsubk   zmm1, zmm1, 0.9
        vsat    zmm1
        vmulps  zmm27, zmm0, zmm1
        ; Fresnel
        vmovk   zmm0, 1.0
        vabs    zmm1, zmm21
        vsubps  zmm0, zmm0, zmm1
        vmulps  zmm1, zmm0, zmm0
        vmulps  zmm1, zmm1, zmm0
        vmulps  zmm28, zmm1, zmm0
        vmulk   zmm28, zmm28, 0.93
        vaddk   zmm28, zmm28, 0.02
        vmovaps zmm26, zmm0
        ; lanes above the horizon keep their own direction
        knotw   k5, k6
        vmovaps zmm23{k5}, zmm20
        vmovaps zmm24{k5}, zmm21
        vmovk   zmm28{k5}, 1.0
        vpxord  zmm27{k5}, zmm27, zmm27
.look:  ; ================ what is seen in direction 23 24 25
        vneg    zmm0, zmm24
        vmovaps zmm4, zmm24
        kmovw   k6, [rsp+960]
        vmovaps zmm4{k6}, zmm0                  ; the half-size sky already holds its own mirror image
        TOFILM  zmm23, zmm4, zmm25, zmm18, zmm19
        vmulk   zmm18, zmm18, 0.5
        vsubk   zmm18, zmm18, 0.5
        vmulk   zmm19, zmm19, 0.5
        vsubk   zmm19, zmm19, 0.5
%assign c 0
%rep 3
        vmovaps zmm0, zmm18
        vmovaps zmm1, zmm19
        lea     rsi, [skR+c*(SW*SH+64)*4]
        mov     ecx, SW
        mov     edx, SH
        call    tex2d
        vmovups [rsp+128+c*64], zmm0
%assign c c+1
%endrep
        ; the shore
        vabs    zmm0, zmm24
        vcmpk   k1, zmm0, lt, 0.085
        kortestw k1, k1
        jz      .noland
        vmovaps zmm0, zmm23
        vmovaps zmm1, zmm25
        call    vatan2
        vmulk   zmm0, zmm0, 6258.234            ; texels per radian
        vaddk   zmm16, zmm0, 8192.0
        vmulk   zmm17, zmm24, 6241.5
        vaddk   zmm17, zmm17, 32.7
        vmink   zmm17, zmm17, 510.0
        mov     rsi, [land_p]
        mov     ecx, LAW
        mov     edx, LAH
        ; minified: average along the azimuth
        vbroadcastss zmm15, [lstep]
        vmulk   zmm0, zmm15, -0.25
        vaddps  zmm0, zmm0, zmm16
        vmovaps zmm1, zmm17
        call    tex2d
        vmovaps zmm14, zmm0
        vmulk   zmm0, zmm15, 0.25
        vaddps  zmm0, zmm0, zmm16
        vmulk   zmm1, zmm15, 0.33
        vaddps  zmm1, zmm1, zmm17
        call    tex2d
        vaddps  zmm14, zmm14, zmm0
        vmulk   zmm14, zmm14, 0.5
        vmovups [rsp+320], zmm14                ; near
        add     rsi, LAW*LAH*4
        vmovaps zmm0, zmm16
        vmovaps zmm1, zmm17
        call    tex2d
        vmovups [rsp+384], zmm0                 ; far
        vbroadcastss zmm13, [r15+L_lhaz*4]
        ; far woods: slate, half dissolved in the glow behind them
%assign c 0
%rep 3
        vmovups zmm1, [rsp+128+c*64]
        VB      zmm2, L_cL0+c
        vmovaps zmm3, zmm1
        vsubps  zmm2, zmm2, zmm1
        vmovk   zmm4, 1.0
        vsubps  zmm4, zmm4, zmm13
        vmulps  zmm4, zmm4, [rsp+384]
        vfmadd231ps zmm1, zmm2, zmm4
        vmovups [rsp+128+c*64], zmm1
%assign c c+1
%endrep
        jmp     .birds
.noland:
        vpxord  zmm0, zmm0, zmm0
        vmovups [rsp+320], zmm0
.birds: ; ---- the flock (mirrored for the water)
        kmovw   k6, [rsp+960]
        kortestw k6, k6
        jnz     .far
        lea     eax, [r12+TTOP]
        imul    rax, rax, TW*4
        add     rax, [tau_s]
        vmovups zmm16, [rax+r14*4+TPAD*4]
        vmovups zmm17, [rax+r14*4+TPAD*4+TW*TH*4]
        jmp     .got
.far:   TOFILM  zmm23, zmm24, zmm25, zmm18, zmm19
        vaddk   zmm18, zmm18, 31.5
        vaddps  zmm19, zmm19, [ttopf]{1to16}
        vsubk   zmm19, zmm19, 0.5
        mov     rsi, [tau_s]
        mov     ecx, TW
        mov     edx, TH
        vmovaps zmm0, zmm18
        vmovaps zmm1, zmm19
        call    tex2d
        vmovaps zmm16, zmm0
        vmovk   zmm1, 3.0                       ; the water softens: three taps up and down
        vbroadcastss zmm2, [k_ksc]
        vmulps  zmm15, zmm1, zmm2
        vmulps  zmm15, zmm15, [rsp+64]
        vaddps  zmm1, zmm19, zmm15
        vmovaps zmm0, zmm18
        call    tex2d
        vaddps  zmm16, zmm16, zmm0
        vsubps  zmm1, zmm19, zmm15
        vmovaps zmm0, zmm18
        call    tex2d
        vaddps  zmm16, zmm16, zmm0
        vmulk   zmm16, zmm16, 0.3333
        vmovaps zmm0, zmm18
        vmovaps zmm1, zmm19
        add     rsi, TW*TH*4
        call    tex2d
        vmovaps zmm17, zmm0
.got:   vneg    zmm0, zmm16
        call    vexp
        vmovaps zmm18, zmm0                     ; light left
        vmaxk   zmm1, zmm16, 1.0e-4
        vdivps  zmm17, zmm17, zmm1
        vsat    zmm17                           ; air in front of the birds
%assign c 0
%rep 3
        vmovups zmm1, [rsp+128+c*64]
        VB      zmm2, L_cK0+c
        vsubps  zmm3, zmm1, zmm2
        vfmadd231ps zmm2, zmm3, zmm17           ; bird, hazed
        vsubps  zmm3, zmm1, zmm2
        vfmadd213ps zmm3, zmm18, zmm2
        ; near trees, hedge, reeds
        VB      zmm2, L_cN0+c
        vsubps  zmm2, zmm2, zmm3
        vfmadd231ps zmm3, zmm2, [rsp+320]
        ; what the water gives back
        vmulps  zmm3, zmm3, zmm28
        VB      zmm2, L_cW0+c
        vmovk   zmm4, 1.0
        vsubps  zmm4, zmm4, zmm28
        vfmadd231ps zmm3, zmm2, zmm4
        ; dry ground
        VB      zmm2, L_cD0+c
        vsubps  zmm2, zmm2, zmm3
        vfmadd231ps zmm3, zmm2, zmm27
        vmulps  zmm3, zmm3, [r15+L_fade*4]{1to16}
        lea     rax, [fbR+c*PIX*4]
        add     rax, rbx
        vmovups [rax+r14*4], zmm3
%assign c c+1
%endrep
        add     r14d, 16
        cmp     r14d, W
        jb      .x
        mov     rsp, rbp
        pop     rbp
        ret
picture:
        vmovss  xmm0, [cam+48]
        vmulss  xmm0, xmm0, [k_ksc]
        vmovss  [focpx], xmm0
        vmovss  xmm1, [k_6258]
        vdivss  xmm1, xmm1, xmm0
        vmovss  [lstep], xmm1                   ; shore texels per film pixel
        vcvtsi2ss xmm0, xmm0, dword [ttopi]
        vmovss  [ttopf], xmm0
        PFOR    sky_row, SH
        PFOR    comp_row, H
        ; ---- the star and its reflection
        mov     r15, [lane_ptr]
        vmovss  xmm0, [r15+L_star*4]
        vucomiss xmm0, [k_eps]
        jbe     .ns
        VB      zmm20, L_stx
        VB      zmm21, L_sty_
        VB      zmm22, L_stz
        TOFILM  zmm20, zmm21, zmm22, zmm4, zmm5
        vmovss  xmm6, [r15+L_star*4]
        vmovss  xmm7, [k_sts]
        vmovss  xmm8, [k_sts]
        call    star_dot
        vbroadcastss zmm0, [timev]              ; the water has not quite stopped (f2 first: it uses zmm0-15)
        vmulk   zmm0, zmm0, 0.55
        vmovk   zmm1, 4.4
        mov     eax, 2
        call    f2
        vmovaps zmm23, zmm0
        vneg    zmm21, zmm21
        TOFILM  zmm20, zmm21, zmm22, zmm4, zmm5
        vmovaps zmm0, zmm23
        vmulss  xmm0, xmm0, [k_stw]
        vmulss  xmm0, xmm0, [k_ksc]
        vaddss  xmm4, xmm4, xmm0
        vmovss  xmm6, [r15+L_star*4]
        vmulss  xmm6, xmm6, [k_str]
        vmovss  xmm7, [k_sts]
        vmovss  xmm8, [k_stv]
        call    star_dot
.ns:    ret
; light at film px xmm4, xmm5; strength xmm6; sigma x, y xmm7, xmm8 (1920 px)
star_dot:
        vmulss  xmm7, xmm7, [k_ksc]
        vmulss  xmm8, xmm8, [k_ksc]
        vmovss  xmm9, [rt_half]
        vmaxss  xmm7, xmm7, xmm9
        vmaxss  xmm8, xmm8, xmm9
        vdivss  xmm7, xmm9, xmm7
        vdivss  xmm8, xmm9, xmm8
        vcvtss2si esi, xmm4
        sub     esi, 24
        js      .e
        cmp     esi, W-56
        jg      .e
        vcvtss2si ecx, xmm5
        lea     edx, [ecx+34]
        sub     ecx, 34
        js      .e
        cmp     edx, H-1
        jg      .e
        vbroadcastss zmm16, xmm4
        vbroadcastss zmm17, xmm5
        vbroadcastss zmm18, xmm6
        vbroadcastss zmm19, xmm7
        vbroadcastss zmm15, xmm8
.y:     xor     ebx, ebx
.x:     lea     eax, [rsi+rbx]
        vpbroadcastd zmm0, eax
        vpaddd  zmm0, zmm0, [rt_iotai]
        vcvtdq2ps zmm0, zmm0
        vaddk   zmm0, zmm0, 0.5
        vsubps  zmm0, zmm0, zmm16
        vmulps  zmm0, zmm0, zmm19
        vcvtsi2ss xmm1, xmm1, ecx
        vbroadcastss zmm1, xmm1
        vaddk   zmm1, zmm1, 0.5
        vsubps  zmm1, zmm1, zmm17
        vmulps  zmm1, zmm1, zmm15
        vmulps  zmm0, zmm0, zmm0
        vfmadd231ps zmm0, zmm1, zmm1
        vaddps  zmm0, zmm0, zmm0
        vneg    zmm0, zmm0
        call    vexp
        vmulps  zmm0, zmm0, zmm18
        imul    r8, rcx, W*4
        add     rax, 0
        mov     eax, eax
        lea     r8, [r8+rax*4]
        vmulk   zmm1, zmm0, 5.2
        vaddps  zmm1, zmm1, [fbR+r8]
        vmovups [fbR+r8], zmm1
        vmulk   zmm1, zmm0, 5.6
        vaddps  zmm1, zmm1, [fbG+r8]
        vmovups [fbG+r8], zmm1
        vmulk   zmm1, zmm0, 6.6
        vaddps  zmm1, zmm1, [fbB+r8]
        vmovups [fbB+r8], zmm1
        add     ebx, 16
        cmp     ebx, 48
        jb      .x
        inc     ecx
        cmp     ecx, edx
        jle     .y
.e:     ret
        section .bss
focpx:  resd 1
ttopf:  resd 1
lstep:  resd 1
        section .rodata
k_6258: dd 6258.234
ttopi:  dd TTOP
k_sts:  dd 1.25
k_stv:  dd 5.5
k_stw:  dd 9.0
k_str:  dd 0.36

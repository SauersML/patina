; drops.inc - what a drop does in the air: the streak before the note, the crown and the jet just after it
        section .bss
        alignb 16
capcol: resd 4
capv:   resd 8
pj:     resd 8
        section .rodata
        align 4
dk_v:   dd 4.8                                          ; fall, m/s
dk_sh:  dd 0.0166667                                    ; shutter
dk_pre: dd -0.075
dk_post: dd 0.42
dk_r:   dd 0.095
dk_g:   dd -4.9
dk_as:  dd 0.30
dk_sm:  dd 0.55
dk_near: dd 0.06
dk_jt:  dd 0.035
dk_jd:  dd 0.17
dk_pi:  dd 3.14159265
dk_jh:  dd 0.060
dk_jr:  dd 0.11
dk_vh:  dd 0.16
dk_vh2: dd 0.42
dk_vz:  dd 0.55
dk_vz2: dd 1.25
dk_dr:  dd 0.0005
dk_dr2: dd 0.0011
dk_tau: dd 6.2831853
dk_10:  dd 9.0
dk_p9:  dd 0.92
dk_35:  dd 0.35
        section .text
; world (xmm0,1,2) -> xmm0,1 pixels, xmm2 pixels per metre, xmm3 depth ; clobbers xmm4-7
project: vsubss xmm0, xmm0, [eye]
        vsubss  xmm1, xmm1, [eye+4]
        vsubss  xmm2, xmm2, [eye+8]
%macro DOT 2
        vmulss  %1, xmm0, [%2]
        vfmadd231ss %1, xmm1, [%2+4]
        vfmadd231ss %1, xmm2, [%2+8]
%endmacro
        DOT     xmm3, fwd
        DOT     xmm4, rgt
        DOT     xmm5, upv
        vmulss  xmm6, xmm3, [pxs]
        vmaxss  xmm6, xmm6, [kr31]
        vmovss  xmm2, [rt_one]
        vdivss  xmm2, xmm2, xmm6
        vmulss  xmm0, xmm4, xmm2
        vaddss  xmm0, xmm0, [rt_w2]
        vmulss  xmm1, xmm5, xmm2
        vmovss  xmm7, [rt_h2]
        vsubss  xmm1, xmm7, xmm1
        ret
; capsule from world capv[0..2] to capv[4..6], radius xmm8 (m), opacity xmm9. Defocus widens and thins it.
capsule: push   rbx
        push    r12
        push    r13
        vmovss  xmm0, [capv+16]
        vmovss  xmm1, [capv+20]
        vmovss  xmm2, [capv+24]
        call    project
        vucomiss xmm3, [dk_near]
        jb      .out
        vmovaps xmm12, xmm0
        vmovaps xmm13, xmm1
        vmovss  xmm0, [capv]
        vmovss  xmm1, [capv+4]
        vmovss  xmm2, [capv+8]
        call    project
        vucomiss xmm3, [dk_near]
        jb      .out
        vmulss  xmm8, xmm8, xmm2                        ; radius, px
        ; circle of confusion = apt |1/z - 1/foc| / pxs
        vmovss  xmm4, [rt_one]
        vdivss  xmm5, xmm4, xmm3
        LANESS  xmm6, L_foc
        vdivss  xmm6, xmm4, xmm6
        vsubss  xmm5, xmm5, xmm6
        vandps  xmm5, xmm5, [kabs]{1to4}
        LANESS  xmm6, L_apt
        vmulss  xmm5, xmm5, xmm6
        vdivss  xmm5, xmm5, [pxs]
        vmulss  xmm5, xmm5, xmm5
        vmulss  xmm6, xmm8, xmm8
        vaddss  xmm5, xmm5, xmm6
        vaddss  xmm5, xmm5, [dk_35]
        vsqrtss xmm5, xmm5, xmm5
        vdivss  xmm6, xmm8, xmm5
        vmulss  xmm9, xmm9, xmm6                        ; thinner
        vmovaps xmm8, xmm5
        ; bounding box
        vminss  xmm4, xmm0, xmm12
        vsubss  xmm4, xmm4, xmm8
        vcvttss2si eax, xmm4
        dec     eax
        and     eax, -16
        jns     .a
        xor     eax, eax
.a:     mov     r12d, eax
        vmaxss  xmm4, xmm0, xmm12
        vaddss  xmm4, xmm4, xmm8
        vcvttss2si r13d, xmm4
        inc     r13d
        cmp     r13d, W-1
        jle     .b
        mov     r13d, W-1
.b:     vminss  xmm4, xmm1, xmm13
        vsubss  xmm4, xmm4, xmm8
        vcvttss2si ebx, xmm4
        dec     ebx
        jns     .c
        xor     ebx, ebx
.c:     vmaxss  xmm4, xmm1, xmm13
        vaddss  xmm4, xmm4, xmm8
        vcvttss2si ecx, xmm4
        inc     ecx
        cmp     ecx, H-1
        jle     .d
        mov     ecx, H-1
.d:     cmp     r12d, r13d
        jg      .out
        cmp     ebx, ecx
        jg      .out
        vsubss  xmm12, xmm12, xmm0                      ; segment
        vsubss  xmm13, xmm13, xmm1
        vmulss  xmm4, xmm12, xmm12
        vfmadd231ss xmm4, xmm13, xmm13
        vaddss  xmm4, xmm4, [dk_dr]
        vmovss  xmm5, [rt_one]
        vdivss  xmm4, xmm5, xmm4
        vbroadcastss zmm16, xmm0
        vbroadcastss zmm17, xmm1
        vbroadcastss zmm18, xmm12
        vbroadcastss zmm19, xmm13
        vbroadcastss zmm20, xmm4
        vbroadcastss zmm21, xmm8
        vbroadcastss zmm22, xmm9
        vbroadcastss zmm23, [capcol]
        vbroadcastss zmm24, [capcol+4]
        vbroadcastss zmm25, [capcol+8]
.y:     vcvtsi2ss xmm0, xmm0, ebx
        vaddss  xmm0, xmm0, [rt_half]
        vbroadcastss zmm1, xmm0
        vsubps  zmm1, zmm1, zmm17
        imul    rax, rbx, W*4
        lea     rdx, [fbR]
        add     rax, rdx
        mov     edx, r12d
.x:     BCI     zmm0, edx
        vcvtdq2ps zmm0, zmm0
        vaddk   zmm0, zmm0, 0.5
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
        vdivps  zmm0, zmm0, zmm21
        vmulk   zmm0, zmm0, 0.68                        ; a soft bead: (1 - d^2)^2
        vfmsub213ps zmm0, zmm0, [rt_one]{1to16}
        vmink   zmm0, zmm0, 0.0
        vmulps  zmm0, zmm0, zmm0
        vmulps  zmm0, zmm0, zmm22
        vmink   zmm0, zmm0, 0.97
%assign i 0
%rep 3
        vmovups zmm3, [rax+rdx*4+i*PIX*4]
        vsubps  zmm4, Z(23+i), zmm3
        vfmadd231ps zmm3, zmm4, zmm0
        vmovups [rax+rdx*4+i*PIX*4], zmm3
%assign i i+1
%endrep
        add     edx, 16
        cmp     edx, r13d
        jle     .x
        inc     ebx
        cmp     ebx, ecx
        jle     .y
.out:   pop     r13
        pop     r12
        pop     rbx
        ret
hs:                                                     ; next hash of ebp -> xmm0 in 0..1 (keeps other registers)
        imul    ebp, ebp, 0x343fd
        add     ebp, 0x269ec3
        mov     eax, ebp
        shr     eax, 9
        and     eax, 0x7fffff
        or      eax, 0x3f800000
        vmovd   xmm0, eax
        vsubss  xmm0, xmm0, [rt_one]
        ret
draw_drops:
        LANESS  xmm0, L_under
        vucomiss xmm0, [rt_half]
        ja      .none
        push    rbx
        push    rbp
        push    r12
        push    r13
        push    r14
        push    r15
        sub     rsp, 56
        ; light in a drop: the whole sky, squeezed
        LANESS  xmm0, L_dropl
%assign i 0
%rep 3
        LANESS  xmm1, L_ambr+i
        LANESS  xmm2, L_sunr+i
        vmulss  xmm2, xmm2, [kp15]
        vaddss  xmm1, xmm1, xmm2
        vmulss  xmm1, xmm1, xmm0
        vmovss  [capcol+i*4], xmm1
%assign i i+1
%endrep
        mov     r12, [events_ptr]
        xor     r13d, r13d
.ev:    cmp     r13d, [score_nev]
        jae     .done
        vmovss  xmm10, [timev]
        vsubss  xmm10, xmm10, [r12]                     ; tau
        vucomiss xmm10, [dk_pre]
        jb      .done                                   ; events are in order
        vucomiss xmm10, [dk_post]
        ja      .nx
        vmovss  [rsp], xmm10
        vmovss  xmm0, [r12+20]
        vmovss  [capv], xmm0
        vmovss  [capv+16], xmm0
        vmovss  xmm0, [r12+24]
        vmovss  [capv+4], xmm0
        vmovss  [capv+20], xmm0
        vucomiss xmm10, [rt_zero]
        jae     .hit
        ; ---- falling
        vxorps  xmm3, xmm3, xmm3
        vmulss  xmm1, xmm10, [dk_v]
        vsubss  xmm1, xmm3, xmm1
        vmovss  [capv+8], xmm1
        vaddss  xmm2, xmm10, [dk_sh]
        vmulss  xmm2, xmm2, [dk_v]
        vsubss  xmm2, xmm3, xmm2
        vmaxss  xmm2, xmm2, xmm3
        vmovss  [capv+24], xmm2
        vmovss  xmm8, [r12+4]
        vmulss  xmm8, xmm8, [dk_r]
        vmovss  xmm9, [dk_as]
        call    capsule
        ; and its reflection
        vxorps  xmm3, xmm3, xmm3
        vsubss  xmm0, xmm3, [capv+8]
        vmovss  [capv+8], xmm0
        vsubss  xmm0, xmm3, [capv+24]
        vmovss  [capv+24], xmm0
        vmovss  xmm8, [r12+4]
        vmulss  xmm8, xmm8, [dk_r]
        vmovss  xmm9, [dk_as]
        vmulss  xmm9, xmm9, [dk_35]
        call    capsule
        jmp     .nx
.hit:   ; ---- the jet: water closes over the hole and stands up
        vsubss  xmm0, xmm10, [dk_jt]
        vdivss  xmm0, xmm0, [dk_jd]
        vucomiss xmm0, [rt_zero]
        jbe     .crown
        vucomiss xmm0, [rt_one]
        jae     .crown
        vmulss  xmm0, xmm0, [dk_pi]
        call    vsin
        vmulss  xmm0, xmm0, [r12+28]
        vmulss  xmm0, xmm0, [dk_jh]
        vmovss  [rsp+8], xmm0
        mov     r14d, 5                                 ; a tapering stack
.jet:   vcvtsi2ss xmm1, xmm1, r14d
        vmulss  xmm1, xmm1, [kfifth]
        vxorps  xmm3, xmm3, xmm3
        vmovss  [capv+8], xmm3
        vmulss  xmm2, xmm1, [rsp+8]
        vmovss  [capv+24], xmm2
        vmovss  xmm4, [kjtap]
        vsubss  xmm4, xmm4, xmm1
        vmulss  xmm4, xmm4, [r12+4]
        vmulss  xmm8, xmm4, [dk_jr]
        vmovss  xmm9, [dk_35]
        call    capsule
        dec     r14d
        jnz     .jet
        ; the bead on top
        vmovss  xmm0, [rsp+8]
        vmovss  [capv+8], xmm0
        vmovss  [capv+24], xmm0
        vmovss  xmm8, [r12+4]
        vmulss  xmm8, xmm8, [dk_jr]
        vmovss  xmm9, [dk_sm]
        call    capsule
.crown: vmovss  xmm0, [r12+28]
        vmulss  xmm0, xmm0, [kn]
        vcvttss2si r14d, xmm0
        add     r14d, 2
        imul    ebp, r13d, 0x9E3779B1
        add     ebp, 12345
.k:     call    hs
        call    hs
        vmulss  xmm0, xmm0, [dk_tau]
        call    vsincos
        vmovss  [rsp+16], xmm0
        vmovss  [rsp+20], xmm1
        call    hs
        vmulss  xmm1, xmm0, [dk_vh2]
        vaddss  xmm1, xmm1, [dk_vh]
        vmovss  [rsp+24], xmm1                          ; outward
        call    hs
        vmulss  xmm1, xmm0, [r12+28]
        vmulss  xmm1, xmm1, [dk_vz2]
        vaddss  xmm1, xmm1, [dk_vz]
        vmovss  [rsp+28], xmm1                          ; up
        call    hs
        vmulss  xmm0, xmm0, xmm0
        vmulss  xmm0, xmm0, [dk_dr2]
        vaddss  xmm0, xmm0, [dk_dr]
        vmovss  [rsp+32], xmm0
        vmovss  xmm10, [rsp]
        xor     ecx, ecx
        lea     rdx, [capv]
.end2:  vmulss  xmm0, xmm10, [dk_g]
        vaddss  xmm0, xmm0, [rsp+28]
        vmulss  xmm0, xmm0, xmm10
        vucomiss xmm0, [rt_zero]
        jb      .nk
        vmovss  [rdx+8], xmm0
        vmulss  xmm1, xmm10, [rsp+24]
        vfmadd231ss xmm1, xmm1, [rt_zero]
        vmovss  xmm2, [r12+4]
        vfmadd231ss xmm1, xmm2, [dk_35]                 ; from the rim
        vmulss  xmm2, xmm1, [rsp+16]
        vaddss  xmm2, xmm2, [r12+20]
        vmovss  [rdx], xmm2
        vmulss  xmm2, xmm1, [rsp+20]
        vaddss  xmm2, xmm2, [r12+24]
        vmovss  [rdx+4], xmm2
        vaddss  xmm10, xmm10, [dk_sh]
        add     rdx, 16
        inc     ecx
        cmp     ecx, 2
        jb      .end2
        vmovss  xmm8, [rsp+32]
        vmovss  xmm9, [dk_sm]
        call    capsule
.nk:    dec     r14d
        jnz     .k
.nx:    add     r12, 32
        inc     r13d
        jmp     .ev
.done:  add     rsp, 56
        pop     r15
        pop     r14
        pop     r13
        pop     r12
        pop     rbp
        pop     rbx
.none:  ret
        section .rodata
        align 4
kfifth: dd 0.2
kjtap:  dd 1.45
kn:     dd 14.0
        section .text

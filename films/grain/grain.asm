; grain.asm - I. Grain
;
; A black steel plate, 40 cm square, and sand. The plate is a sum of its own eigenmodes (the ones patina is playing at
; this moment); where it moves hard enough to beat gravity it throws the grains that rest on it, a little up, a little
; sideways, at random. Where it does not move they stay. That is the entire rule. No grain knows the figure.
;
; World: plate = [-1,1]^2 at z = 0, one unit = 20 cm, g = 49 units/s^2.
        %include "lib/rt.inc"
        %include "grain/build/lanes.inc"
        %include "grain/build/paths.inc"        ; P_MODES, NM
%define N       (640*1024)                      ; grains
%define CH      4096                            ; grains per work item
%define FG      512                             ; field grid (modes are sampled on it)
%define DG      1024                            ; pile grid
%define SUB     4                               ; physics steps per frame
%define SMAX    16                              ; shutter/lens samples per frame, at most

%macro LAMPF 4                                  ; %4 = |P|^2 / |P - (x,y,z)|^2
        push    rax
        sub     rsp, 192
        vmovups [rsp], zmm5
        vmovups [rsp+64], zmm6
        vmovups [rsp+128], zmm7
        mov     rax, [lane_ptr]
        vbroadcastss zmm5, [rax+L_px*4]
        vmulps  zmm7, zmm5, zmm5
        vsubps  zmm5, zmm5, %1
        vmulps  zmm6, zmm5, zmm5
        vbroadcastss zmm5, [rax+L_py*4]
        vfmadd231ps zmm7, zmm5, zmm5
        vsubps  zmm5, zmm5, %2
        vfmadd231ps zmm6, zmm5, zmm5
        vbroadcastss zmm5, [rax+L_pz*4]
        vfmadd231ps zmm7, zmm5, zmm5
        vsubps  zmm5, zmm5, %3
        vfmadd231ps zmm6, zmm5, zmm5
        vaddk   zmm6, zmm6, 2.2
        vaddk   zmm7, zmm7, 2.2
        vdivps  %4, zmm7, zmm6
        vmovups zmm5, [rsp]
        vmovups zmm6, [rsp+64]
        vmovups zmm7, [rsp+128]
        add     rsp, 192
        pop     rax
%endmacro
        section .rodata
p_modes: db P_MODES, 0
        align 4
c_dt:   dd 0.00833333
c_gdt:  dd 0.40833333                           ; g*dt
c_n1:   dd -1.0

        section .bss
        alignb 64
gx:     resd N
gy:     resd N
gz:     resd N
gvx:    resd N
gvy:    resd N
gvz:    resd N
ox:     resd N                                  ; where it was a frame ago
oy:     resd N
oz:     resd N
gu:     resd N                                  ; its place in the pile, 0 bottom .. 1 top
gr:     resd N                                  ; radius
cr:     resd N                                  ; colour this frame (lit)
cg:     resd N
cb:     resd N
fA:     resd FG*FG+16                           ; |plate acceleration| envelope
fX:     resd FG*FG+16                           ; its gradient
fY:     resd FG*FG+16
cnt:    resd DG*DG*2                            ; grain counts, one grid per thread
pile:   resd DG*DG+16                           ; pile height
pilt:   resd DG*DG+16
pileS:  resd DG*DG+16
scnt:   resd DG*DG*2                            ; shadows on the plate
shad:   resd DG*DG+16
modes:  resq 1
step_i: resd 1
nact:   resd 1
nsamp:  resd 1
f_w:    resd 1
f_h:    resd 1
        alignb 64
zb:     resd PIX*2                              ; per thread: depth, packed colour
pb:     resd PIX*2
acR:    resd PIX*2                              ; per thread: accumulated light and coverage
acG:    resd PIX*2
acB:    resd PIX*2
acC:    resd PIX*2

        section .text
film_init:
        mov     eax, W
        vcvtsi2ss xmm0, xmm0, eax
        vmovss  [f_w], xmm0
        mov     eax, H
        vcvtsi2ss xmm0, xmm0, eax
        vmovss  [f_h], xmm0
        lea     rdi, [p_modes]
        call    rt_load
        mov     [modes], rax
        PFOR    ini, N/CH
        mov     dword [rt_nthreads], 2          ; two grids, two depth buffers: exactly two workers
        ret
ini:    imul    ebx, edi, CH
        mov     r12d, CH/16
.l:     vpbroadcastd zmm0, ebx
        vpaddd  zmm16, zmm0, [rt_iotai]
        vpmulk  zmm0, zmm16, 0x2c1b3c6d
        call    vhashf
        vmovaps [gu+rbx*4], zmm0
        vpmulk  zmm0, zmm16, 0x297a2d39
        call    vhashf
        vmulps  zmm0, zmm0, zmm0
        vmulk   zmm0, zmm0, 0.0009
        vaddk   zmm0, zmm0, 0.00085
        vmovaps [gr+rbx*4], zmm0
        vmovk   zmm0, -9.0                      ; still in the jar
        vmovaps [gz+rbx*4], zmm0
        vmovaps [oz+rbx*4], zmm0
        add     ebx, 16
        dec     r12d
        jnz     .l
        ret

; ---------------------------------------------------------------- the plate's motion, on a grid
film_step:
        mov     rax, [lane_ptr]
        vmovss  xmm0, [rax+L_poured*4]
        vcvttss2si ecx, xmm0
        mov     [nact], ecx
        PFOR    field, FG/16
        PFOR    grad, FG/16
        ; piles from where the sand was at the end of the last frame
        call    count_piles
        PFOR    save, N/CH
        mov     r12d, SUB
.s:     push    r12
        push    r12
        PFOR    move, N/CH
        inc     dword [step_i]
        pop     r12
        pop     r12
        dec     r12d
        jnz     .s
        ret
field:  imul    r13d, edi, 16*FG                ; 16 rows of A^2 = sum (amp_m phi_m)^2
        lea     rdi, [fA]
        lea     rdi, [rdi+r13*4]
        mov     ecx, FG
        vpxord  zmm0, zmm0, zmm0
        mov     rax, rdi
.z:     vmovaps [rax], zmm0
        add     rax, 64
        dec     ecx
        jnz     .z
        mov     r8, [lane_ptr]
        mov     r9, [modes]
        lea     r9, [r9+r13*4]
        xor     r10d, r10d
.m:     vmovss  xmm1, [r8+L_amp0*4+r10*4]
        vucomiss xmm1, [m_eps]
        jb      .nm
        vbroadcastss zmm1, xmm1
        xor     eax, eax
.p:     vmulps  zmm2, zmm1, [r9+rax]
        vmovaps zmm3, [rdi+rax]
        vfmadd231ps zmm3, zmm2, zmm2
        vmovaps [rdi+rax], zmm3
        add     eax, 64
        cmp     eax, 16*FG*4
        jb      .p
.nm:    add     r9, FG*FG*4
        inc     r10d
        cmp     r10d, NM
        jb      .m
        ret
        section .rodata
m_eps:  dd 0.0005
        section .text
grad:   shl     edi, 4                          ; |grad A| pieces; A itself = sqrt
        mov     r12d, edi
        lea     r13d, [edi+16]
.y:     mov     eax, r12d
        lea     ecx, [eax-1]
        lea     edx, [eax+1]
        xor     ebx, ebx
        test    ecx, ecx
        cmovs   ecx, ebx
        mov     ebx, FG-1
        cmp     edx, ebx
        cmova   edx, ebx
        imul    eax, eax, FG*4
        imul    ecx, ecx, FG*4
        imul    edx, edx, FG*4
        lea     r8, [fA]
        lea     r9, [r8+rcx]
        lea     r10, [r8+rdx]
        add     r8, rax
        lea     r11, [fX]
        add     r11, rax
        lea     r14, [fY]
        add     r14, rax
        xor     ebx, ebx
.x:     vmovups zmm0, [r8+rbx+4]
        vsubps  zmm0, zmm0, [r8+rbx-4]
        vmovups zmm1, [r10+rbx]
        vsubps  zmm1, zmm1, [r9+rbx]
        vmovups zmm2, [r8+rbx]
        vsqrtps zmm2, zmm2
        vaddk   zmm3, zmm2, 0.02
        vmulk   zmm3, zmm3, 0.015625            ; d(A^2)/dx / 2A   (cell = 2/512, central: /(2*cell) = 128, /2)
        vdivps  zmm0, zmm0, zmm3
        vdivps  zmm1, zmm1, zmm3
        vmovaps [r11+rbx], zmm0
        vmovaps [r14+rbx], zmm1
        add     ebx, 64
        cmp     ebx, FG*4
        jb      .x
        inc     r12d
        cmp     r12d, r13d
        jb      .y
        ret

; ---------------------------------------------------------------- piles: count grains per cell, smooth
count_piles:
        PFOR    zcnt, 2
        PFOR    cntg, N/CH
        PFOR    blur1, DG/16
        PFOR    blur2, DG/16
        PFOR    blur3, DG/16
        ret
zcnt:   lea     rax, [cnt]
        lea     rcx, [scnt]
        imul    rdi, rdi, DG*DG*4
        add     rax, rdi
        add     rcx, rdi
        vpxord  zmm0, zmm0, zmm0
        mov     edx, DG*DG/16
.l:     vmovaps [rax], zmm0
        vmovaps [rcx], zmm0
        add     rax, 64
        add     rcx, 64
        dec     edx
        jnz     .l
        ret
cntg:   imul    ebx, edi, CH
        imul    rsi, rsi, DG*DG*4
        lea     r8, [cnt]
        add     r8, rsi
        lea     r9, [scnt]
        add     r9, rsi
        lea     r12d, [ebx+CH]
        LANE    zmm20, L_lx                     ; toward the light: x/z, y/z
        LANE    zmm21, L_ly
        sub     rsp, 128
.v:     vmovaps zmm0, [gx+rbx*4]
        vmovaps zmm1, [gy+rbx*4]
        vmovaps zmm2, [gz+rbx*4]
        vmovaps zmm4, zmm0
        vmovaps zmm5, zmm1
        vaddk   zmm0, zmm0, 1.0
        vaddk   zmm1, zmm1, 1.0
        vmulk   zmm0, zmm0, 512.0
        vmulk   zmm1, zmm1, 512.0
        vcvtps2dq zmm0, zmm0
        vcvtps2dq zmm1, zmm1
        vpcmpltud k1, zmm0, [dgd]{1to16}
        vpcmpltud k1{k1}, zmm1, [dgd]{1to16}
        vcmpk   k2, zmm2, gt, -0.02             ; on or above the plate
        vcmpk   k3, zmm2, lt, 0.03              ; resting (or nearly): part of a pile
        kandw   k3, k3, k2
        kandw   k3, k3, k1
        vpslld  zmm1, zmm1, 10
        vpaddd  zmm0, zmm0, zmm1
        vmovdqu32 [rsp], zmm0
        ; its shadow on the plate
        vmaxk   zmm2, zmm2, 0.0
        vfnmadd231ps zmm4, zmm2, zmm20
        vfnmadd231ps zmm5, zmm2, zmm21
        vaddk   zmm0, zmm4, 1.0
        vaddk   zmm1, zmm5, 1.0
        vmulk   zmm0, zmm0, 512.0
        vmulk   zmm1, zmm1, 512.0
        vcvtps2dq zmm0, zmm0
        vcvtps2dq zmm1, zmm1
        vpcmpltud k1, zmm0, [dgd]{1to16}
        vpcmpltud k1{k1}, zmm1, [dgd]{1to16}
        kandw   k2, k2, k1
        vpslld  zmm1, zmm1, 10
        vpaddd  zmm0, zmm0, zmm1
        vmovdqu32 [rsp+64], zmm0
        kmovw   eax, k3
        kmovw   ecx, k2
.a:     test    eax, eax
        jz      .b
        tzcnt   edx, eax
        blsr    eax, eax
        mov     edx, [rsp+rdx*4]
        inc     dword [r8+rdx*4]
        jmp     .a
.b:     test    ecx, ecx
        jz      .c
        tzcnt   edx, ecx
        blsr    ecx, ecx
        mov     edx, [rsp+rdx*4+64]
        inc     dword [r9+rdx*4]
        jmp     .b
.c:     add     ebx, 16
        cmp     ebx, r12d
        jb      .v
        add     rsp, 128
        ret
        section .rodata
        align 4
dgd:    dd DG
        section .text
%macro ROWCL 3                                  ; %1 = byte offset of row (r12d+%2) clamped, %3 tmp
        lea     %1d, [r12d+%2]
        xor     %3, %3
        test    %1d, %1d
        cmovs   %1d, %3
        mov     %3, DG-1
        cmp     %1d, %3
        cmova   %1d, %3
        imul    %1d, %1d, DG*4
%endmacro
; vertical 1 4 6 4 1 of both counters into pilt/shad(tmp), then horizontal into pile/shad
blur1:  shl     edi, 4
        mov     r12d, edi
        lea     r13d, [edi+16]
.y:     ROWCL   r8, -3, ecx
        ROWCL   r9, -1, ecx
        ROWCL   r10, 1, ecx
        ROWCL   r11, 3, ecx
        imul    r14d, r12d, DG*4
        lea     rsi, [cnt]
        lea     rdi, [cnt+DG*DG*4]
        lea     rbp, [pilt]
        mov     edx, 2
.g:     xor     ebx, ebx
.x:     lea     rax, [rsi+rbx]
        lea     rcx, [rdi+rbx]
        vmovdqa32 zmm0, [rax+r14]
        vpaddd  zmm0, zmm0, [rcx+r14]
        vmovdqa32 zmm1, [rax+r9]
        vpaddd  zmm1, zmm1, [rcx+r9]
        vpaddd  zmm1, zmm1, [rax+r10]
        vpaddd  zmm1, zmm1, [rcx+r10]
        vmovdqa32 zmm2, [rax+r8]
        vpaddd  zmm2, zmm2, [rcx+r8]
        vpaddd  zmm2, zmm2, [rax+r11]
        vpaddd  zmm2, zmm2, [rcx+r11]
        vcvtdq2ps zmm0, zmm0
        vcvtdq2ps zmm1, zmm1
        vcvtdq2ps zmm2, zmm2
        vmulk   zmm0, zmm0, 0.26
        vma231k zmm0, zmm1, 0.23
        vma231k zmm0, zmm2, 0.14
        lea     rax, [rbp+r14]
        vmovaps [rax+rbx], zmm0
        add     ebx, 64
        cmp     ebx, DG*4
        jb      .x
        lea     rsi, [scnt]
        lea     rdi, [scnt+DG*DG*4]
        lea     rbp, [shad]
        dec     edx
        jnz     .g
        inc     r12d
        cmp     r12d, r13d
        jb      .y
        ret
blur2:  shl     edi, 4
        mov     r12d, edi
        lea     r13d, [edi+16]
.y:     imul    eax, r12d, DG*4
        lea     rsi, [pilt]
        add     rsi, rax
        lea     rdi, [pile]
        add     rdi, rax
        lea     rbp, [shad]
        add     rbp, rax
        xor     ebx, ebx
.x:     vmovups zmm0, [rsi+rbx]
        vmulk   zmm0, zmm0, 0.26
        vmovups zmm1, [rsi+rbx-4]
        vaddps  zmm1, zmm1, [rsi+rbx+4]
        vma231k zmm0, zmm1, 0.23
        vmovups zmm1, [rsi+rbx-12]
        vaddps  zmm1, zmm1, [rsi+rbx+12]
        vma231k zmm0, zmm1, 0.14
        vmulk   zmm0, zmm0, 0.00135             ; grains per cell -> height (volume/area, loose packing)
        vmovaps [rdi+rbx], zmm0
        add     ebx, 64
        cmp     ebx, DG*4
        jb      .x
        inc     r12d
        cmp     r12d, r13d
        jb      .y
        ret
blur3:  shl     edi, 4                          ; pileS = (1 2 1)^2 / 16 of pile, two cells apart
        mov     r12d, edi
        lea     r13d, [edi+16]
.y:     ROWCL   r9, -2, ecx
        ROWCL   r10, 2, ecx
        imul    r14d, r12d, DG*4
        lea     rsi, [pile]
        lea     rdi, [pileS]
        add     rdi, r14
        add     r9, rsi
        add     r10, rsi
        add     r14, rsi
        xor     ebx, ebx
.x:     vmovups zmm0, [r14+rbx]
        vmulk   zmm0, zmm0, 0.25
        vmovups zmm1, [r9+rbx]
        vaddps  zmm1, zmm1, [r10+rbx]
        vaddps  zmm1, zmm1, [r14+rbx-8]
        vaddps  zmm1, zmm1, [r14+rbx+8]
        vma231k zmm0, zmm1, 0.125
        vmovups zmm1, [r9+rbx-8]
        vaddps  zmm1, zmm1, [r9+rbx+8]
        vaddps  zmm1, zmm1, [r10+rbx-8]
        vaddps  zmm1, zmm1, [r10+rbx+8]
        vma231k zmm0, zmm1, 0.0625
        vmovaps [rdi+rbx], zmm0
        add     ebx, 64
        cmp     ebx, DG*4
        jb      .x
        inc     r12d
        cmp     r12d, r13d
        jb      .y
        ret
save:   imul    ebx, edi, CH
        lea     r12d, [ebx+CH]
.l:     vmovaps zmm0, [gx+rbx*4]
        vmovaps [ox+rbx*4], zmm0
        vmovaps zmm0, [gy+rbx*4]
        vmovaps [oy+rbx*4], zmm0
        vmovaps zmm0, [gz+rbx*4]
        vmovaps [oz+rbx*4], zmm0
        add     ebx, 16
        cmp     ebx, r12d
        jb      .l
        ret

; ---------------------------------------------------------------- one step of 16 grains at a time
%macro GATH 4                                   ; %1 = grid[%2 + index zmm%3] under k-copy k7, mask %4
        kmovw   k7, %4
        vpxord  %1, %1, %1
        vgatherdps %1{k7}, [%2+%3*4]
%endmacro
%macro RND 2                                    ; %1 = uniform 0..1 from the chunk's id/step seed, %2 = salt
        vpaddk  zmm0, zmm31, %2
        call    vhashf
        vmovaps %1, zmm0
%endmacro
move:   imul    ebx, edi, CH
        cmp     ebx, [nact]
        jae     .out
        lea     r12d, [ebx+CH]
        imul    eax, [step_i], 0x6a09e667
        vpbroadcastd zmm30, eax
        lea     r8, [fA]
        lea     r9, [fX]
        lea     r10, [fY]
        lea     r11, [pileS]
.v:     vpbroadcastd zmm0, ebx
        vpaddd  zmm29, zmm0, [rt_iotai]
        vpcmpltud k6, zmm29, [nact]{1to16}      ; poured
        vpmulk  zmm0, zmm29, 0x9e3779b1
        vpaddd  zmm31, zmm0, zmm30
        vmovaps zmm16, [gx+rbx*4]
        vmovaps zmm17, [gy+rbx*4]
        vmovaps zmm18, [gz+rbx*4]
        vmovaps zmm19, [gvx+rbx*4]
        vmovaps zmm20, [gvy+rbx*4]
        vmovaps zmm21, [gvz+rbx*4]
        ; ---- newly poured: start in the air under the spout
        vcmpk   k1, zmm18, lt, -8.5
        vcmpk   k2, zmm18, lt, -7.5             ; ...or thrown clean off, and now coming back down
        RND     zmm22, 0x0f0f
        LANE    zmm1, L_refill
        vcmpps  k2{k2}, zmm22, zmm1, 1
        korw    k1, k1, k2
        kandw   k1, k1, k6
        kortestw k1, k1
        jz      .old
        RND     zmm22, 0x1111
        RND     zmm23, 0x2222
        RND     zmm24, 0x3333
        vmaxk   zmm0, zmm22, 1.0e-6
        call    vln
        vmulk   zmm0, zmm0, -2.0
        vsqrtps zmm22, zmm0                     ; Rayleigh radius
        vmulk   zmm0, zmm23, 6.2831853
        call    vsincos
        vmulps  zmm0, zmm0, zmm22
        vmulps  zmm1, zmm1, zmm22
        LANE    zmm2, L_pour_s
        LANE    zmm3, L_pour_x
        LANE    zmm4, L_pour_y
        vfmadd213ps zmm0, zmm2, zmm3
        vfmadd213ps zmm1, zmm2, zmm4
        vmovaps zmm16{k1}, zmm0
        vmovaps zmm17{k1}, zmm1
        vmulk   zmm0, zmm24, 0.7
        LANE    zmm1, L_pour_h
        vaddps  zmm0, zmm0, zmm1
        vmovaps zmm18{k1}, zmm0
        vpxord  zmm0, zmm0, zmm0
        vmovaps zmm19{k1}, zmm0
        vmovaps zmm20{k1}, zmm0
        vmovk   zmm0, -5.0
        vmovaps zmm21{k1}, zmm0
        vmovaps [ox+rbx*4]{k1}, zmm16           ; no streak from the jar
        vmovaps [oy+rbx*4]{k1}, zmm17
        vmovaps [oz+rbx*4]{k1}, zmm18
.old:   ; ---- over the plate?
        vabs    zmm0, zmm16
        vabs    zmm1, zmm17
        vmaxps  zmm0, zmm0, zmm1
        vcmpk   k2, zmm0, lt, 0.9995
        kandw   k2, k2, k6
        vcmpk   k3, zmm18, gt, -0.012
        kandw   k2, k2, k3                      ; k2: a plate is under it
        ; field cell (nearest, dithered by the grain's own hash so the grid never prints through)
        RND     zmm26, 0x4444
        RND     zmm27, 0x5555
        vaddk   zmm0, zmm16, 1.0
        vmulk   zmm0, zmm0, 256.0
        vaddps  zmm0, zmm0, zmm26
        vsubk   zmm0, zmm0, 0.5
        vaddk   zmm1, zmm17, 1.0
        vmulk   zmm1, zmm1, 256.0
        vaddps  zmm1, zmm1, zmm27
        vsubk   zmm1, zmm1, 0.5
        vmaxk   zmm0, zmm0, 0.0
        vmaxk   zmm1, zmm1, 0.0
        vmink   zmm0, zmm0, 511.0
        vmink   zmm1, zmm1, 511.0
        vcvttps2dq zmm0, zmm0
        vcvttps2dq zmm1, zmm1
        vpslld  zmm1, zmm1, 9
        vpaddd  zmm28, zmm0, zmm1
        GATH    zmm22, r8, zmm28, k2            ; A
        ; pile height and slope
        vaddk   zmm0, zmm16, 1.0
        vmulk   zmm0, zmm0, 512.0
        vaddk   zmm1, zmm17, 1.0
        vmulk   zmm1, zmm1, 512.0
        vmaxk   zmm0, zmm0, 1.0
        vmaxk   zmm1, zmm1, 1.0
        vmink   zmm0, zmm0, 1022.0
        vmink   zmm1, zmm1, 1022.0
        vcvtps2dq zmm0, zmm0
        vcvtps2dq zmm1, zmm1
        vpslld  zmm1, zmm1, 10
        vpaddd  zmm25, zmm0, zmm1
        GATH    zmm23, r11, zmm25, k2           ; h
        vmulps  zmm24, zmm23, [gu+rbx*4]
        vaddps  zmm24, zmm24, [gr+rbx*4]        ; where it rests
        ; ---- flight
        vsubps  zmm21, zmm21, [c_gdt]{1to16}
        vmulk   zmm19, zmm19, 0.9985
        vmulk   zmm20, zmm20, 0.9985
        vbroadcastss zmm10, [c_dt]
        vfmadd231ps zmm16, zmm19, zmm10
        vfmadd231ps zmm17, zmm20, zmm10
        vfmadd231ps zmm18, zmm21, zmm10
        ; ---- landing: at or below its resting height, over the plate
        vcmpps  k3, zmm18, zmm24, 2
        kandw   k3, k3, k2
        kortestw k3, k3
        jz      .st
        vmovaps zmm18{k3}, zmm24
        ; does the plate throw it?  acceleration in g, against a threshold that differs by grain and moment
        RND     zmm11, 0x6666
        LANE    zmm12, L_drive
        vmulps  zmm12, zmm12, zmm22             ; drive * A
        vaddk   zmm0, zmm11, 0.25
        vmulps  zmm0, zmm0, zmm12
        vcmpk   k4, zmm0, gt, 0.16
        kandw   k4, k4, k3                      ; thrown
        kandnw  k5, k4, k3                      ; at rest
        ; rest: friction; slide down slopes steeper than repose
        vpxord  zmm0, zmm0, zmm0
        vmovaps zmm19{k5}, zmm0
        vmovaps zmm20{k5}, zmm0
        vmovaps zmm21{k5}, zmm0
        kortestw k4, k4
        jz      .slide
        RND     zmm13, 0x7777
        RND     zmm14, 0x8888
        vmulk   zmm0, zmm13, 6.2831853
        call    vsincos
        vmulps  zmm15, zmm14, zmm14             ; heights: many small hops, a few wild ones
        vaddk   zmm15, zmm15, 0.12
        LANE    zmm2, L_hop
        vmulps  zmm2, zmm2, zmm12
        vmulps  zmm2, zmm2, zmm15
        LANE    zmm4, L_vmax                    ; the air and the grain's own bounciness: v / (1 + v/vmax)
        vdivps  zmm4, zmm2, zmm4
        vaddk   zmm4, zmm4, 1.0
        vdivps  zmm2, zmm2, zmm4
        vmovaps zmm21{k4}, zmm2                 ; up
        LANE    zmm3, L_spread
        vmulps  zmm3, zmm3, zmm2
        vmulps  zmm0, zmm0, zmm3
        vmulps  zmm1, zmm1, zmm3
        ; the tilted plate deals it downhill in amplitude, toward the still lines
        GATH    zmm4, r9, zmm28, k4
        GATH    zmm5, r10, zmm28, k4
        LANE    zmm6, L_deal
        vmulps  zmm4, zmm4, zmm6
        vmulps  zmm5, zmm5, zmm6
        vmulps  zmm6, zmm4, zmm4                ; soft limit on the drift
        vfmadd231ps zmm6, zmm5, zmm5
        vaddk   zmm6, zmm6, 1.0
        vrsqrt14ps zmm6, zmm6
        vmulk   zmm6, zmm6, 0.55
        vfnmadd231ps zmm0, zmm4, zmm6
        vfnmadd231ps zmm1, zmm5, zmm6
        vmovaps zmm19{k4}, zmm0
        vmovaps zmm20{k4}, zmm1
.slide: ; slope of the pile
        kmovw   k7, k3
        vpxord  zmm0, zmm0, zmm0
        vgatherdps zmm0{k7}, [r11+zmm25*4+4]
        kmovw   k7, k3
        vpxord  zmm1, zmm1, zmm1
        vgatherdps zmm1{k7}, [r11+zmm25*4-4]
        kmovw   k7, k3
        vpxord  zmm2, zmm2, zmm2
        vgatherdps zmm2{k7}, [r11+zmm25*4+DG*4]
        kmovw   k7, k3
        vpxord  zmm3, zmm3, zmm3
        vgatherdps zmm3{k7}, [r11+zmm25*4-DG*4]
        vsubps  zmm0, zmm0, zmm1
        vsubps  zmm2, zmm2, zmm3
        vmulk   zmm0, zmm0, 256.0               ; slope
        vmulk   zmm2, zmm2, 256.0
        vmulps  zmm3, zmm0, zmm0
        vfmadd231ps zmm3, zmm2, zmm2
        vcmpk   k5, zmm3, gt, 0.16              ; tan^2 of repose
        kandw   k5, k5, k3
        vsqrtps zmm4, zmm3
        vmaxk   zmm4, zmm4, 1.0e-6
        RND     zmm5, 0x9999
        vmovaps zmm6, zmm5
        vmulk   zmm6, zmm6, 0.0050
        vdivps  zmm6, zmm6, zmm4
        vfnmadd231ps zmm16{k5}, zmm0, zmm6
        vfnmadd231ps zmm17{k5}, zmm2, zmm6
.st:    vcmpk   k1, zmm18, lt, -6.0             ; lost in the dark: park it for good
        vmovk   zmm0, -8.0
        vmovaps zmm18{k1}, zmm0
        vpxord  zmm0, zmm0, zmm0
        vmovaps zmm21{k1}, zmm0
        knotw   k1, k6
        vmovk   zmm0, -9.0
        vmovaps zmm18{k1}, zmm0
        vmovaps [gx+rbx*4], zmm16
        vmovaps [gy+rbx*4], zmm17
        vmovaps [gz+rbx*4], zmm18
        vmovaps [gvx+rbx*4], zmm19
        vmovaps [gvy+rbx*4], zmm20
        vmovaps [gvz+rbx*4], zmm21
        add     ebx, 16
        cmp     ebx, r12d
        jb      .v
.out:   ret

; ================================================================ picture
film_draw:
        mov     rax, [lane_ptr]
        vmovss  xmm0, [rax+L_exposure*4]
        vmovss  [rt_exposure], xmm0
        vmovss  xmm0, [rax+L_bloom*4]
        vmovss  [rt_bloom], xmm0
        vmovss  xmm0, [rax+L_samples*4]
        vcvtss2si ecx, xmm0
        mov     [nsamp], ecx
        call    count_piles                     ; piles and shadows where the sand is now
        PFOR    light, N/CH
        PFOR    zacc, 2
        PFOR    sample, [nsamp]
        PFOR    plate, H
        ret
zacc:   imul    rdi, rdi, PIX*4
        vpxord  zmm0, zmm0, zmm0
        lea     rax, [acR]
        add     rax, rdi
        lea     rcx, [acG]
        add     rcx, rdi
        lea     rdx, [acB]
        add     rdx, rdi
        lea     r8, [acC]
        add     r8, rdi
        mov     edi, PIX*4
.l:     sub     edi, 64
        vmovaps [rax+rdi], zmm0
        vmovaps [rcx+rdi], zmm0
        vmovaps [rdx+rdi], zmm0
        vmovaps [r8+rdi], zmm0
        jnz     .l
        ret

; ---------------------------------------------------------------- light each grain once per frame
; key: a warm lamp low at one side (lx/lz, ly/lz lanes); fill: cool sky; glint: one random facet that turns in flight
light:  imul    ebx, edi, CH
        lea     r12d, [ebx+CH]
        lea     r11, [pileS]
        LANE    zmm20, L_lx
        LANE    zmm21, L_ly
        ; unit light vector zmm17,18,19
        vmulps  zmm0, zmm20, zmm20
        vfmadd231ps zmm0, zmm21, zmm21
        vaddk   zmm0, zmm0, 1.0
        vrsqrt14ps zmm19, zmm0
        vmulps  zmm17, zmm20, zmm19
        vmulps  zmm18, zmm21, zmm19
.v:     vmovaps zmm22, [gx+rbx*4]
        vmovaps zmm23, [gy+rbx*4]
        vmovaps zmm24, [gz+rbx*4]
        vpbroadcastd zmm0, ebx
        vpaddd  zmm31, zmm0, [rt_iotai]
        vpmulk  zmm31, zmm31, 0x9e3779b1
        ; cell
        vaddk   zmm0, zmm22, 1.0
        vmulk   zmm0, zmm0, 512.0
        vaddk   zmm1, zmm23, 1.0
        vmulk   zmm1, zmm1, 512.0
        vcvtps2dq zmm0, zmm0
        vcvtps2dq zmm1, zmm1
        vpcmpltud k1, zmm0, [dg2]{1to16}
        vpcmpltud k1{k1}, zmm1, [dg2]{1to16}
        vptestmd k2, zmm0, zmm0
        kandw   k1, k1, k2
        vptestmd k2, zmm1, zmm1
        kandw   k1, k1, k2
        vpslld  zmm1, zmm1, 10
        vpaddd  zmm25, zmm0, zmm1
        GATH    zmm26, r11, zmm25, k1           ; h here
        kmovw   k7, k1
        vpxord  zmm0, zmm0, zmm0
        vgatherdps zmm0{k7}, [r11+zmm25*4+4]
        kmovw   k7, k1
        vpxord  zmm1, zmm1, zmm1
        vgatherdps zmm1{k7}, [r11+zmm25*4-4]
        vsubps  zmm27, zmm1, zmm0
        kmovw   k7, k1
        vpxord  zmm0, zmm0, zmm0
        vgatherdps zmm0{k7}, [r11+zmm25*4+DG*4]
        kmovw   k7, k1
        vpxord  zmm1, zmm1, zmm1
        vgatherdps zmm1{k7}, [r11+zmm25*4-DG*4]
        vsubps  zmm28, zmm1, zmm0
        vmulk   zmm27, zmm27, 256.0
        vmulk   zmm28, zmm28, 256.0
        ; shadow of the neighbouring ridge: walk toward the lamp over the pile
        vpxord  zmm29, zmm29, zmm29             ; deepest burial
        vmovk   zmm10, 0.006
        mov     ecx, 5
.sh:    vmovaps zmm0, zmm22
        vfmadd231ps zmm0, zmm10, zmm20
        vmovaps zmm1, zmm23
        vfmadd231ps zmm1, zmm10, zmm21
        vaddk   zmm0, zmm0, 1.0
        vmulk   zmm0, zmm0, 512.0
        vaddk   zmm1, zmm1, 1.0
        vmulk   zmm1, zmm1, 512.0
        vcvtps2dq zmm0, zmm0
        vcvtps2dq zmm1, zmm1
        vpcmpltud k2, zmm0, [dgd]{1to16}
        vpcmpltud k2{k2}, zmm1, [dgd]{1to16}
        vpslld  zmm1, zmm1, 10
        vpaddd  zmm0, zmm0, zmm1
        GATH    zmm1, r11, zmm0, k2
        vsubps  zmm1, zmm1, zmm24
        vsubps  zmm1, zmm1, zmm10
        vmaxps  zmm29, zmm29, zmm1
        vmulk   zmm10, zmm10, 1.7
        dec     ecx
        jnz     .sh
        vmulk   zmm29, zmm29, -420.0
        vmovaps zmm0, zmm29
        call    vexp
        vmovaps zmm29, zmm0                     ; key visibility
        ; normal: pile slope plus the grain's own random tilt
        RND     zmm10, 0x0101
        RND     zmm11, 0x0202
        RND     zmm12, 0x0303
        vsubk   zmm10, zmm10, 0.5
        vsubk   zmm11, zmm11, 0.5
        vmovaps zmm0, zmm27
        vma231k zmm0, zmm10, 1.7
        vmovaps zmm1, zmm28
        vma231k zmm1, zmm11, 1.7
        vmovk   zmm2, 1.0
        call    vnorm3
        vmulps  zmm3, zmm0, zmm17
        vfmadd231ps zmm3, zmm1, zmm18
        vfmadd231ps zmm3, zmm2, zmm19
        vaddk   zmm3, zmm3, 0.12                ; quartz lets light round its edge
        vmaxk   zmm3, zmm3, 0.0
        vmulps  zmm13, zmm3, zmm29              ; key diffuse
        ; how buried
        vmovaps zmm4, zmm26
        vaddk   zmm4, zmm4, 0.0015
        vdivps  zmm4, zmm24, zmm4
        vmaxk   zmm4, zmm4, 0.0
        vmink   zmm4, zmm4, 1.0
        vmulps  zmm4, zmm4, zmm4
        vmaxk   zmm4, zmm4, 0.0
        vmulk   zmm4, zmm4, 0.75
        vaddk   zmm4, zmm4, 0.25
        vmovaps zmm14, zmm4                     ; ambient occlusion
        vmulps  zmm13, zmm13, zmm14
        ; glint: a facet normal, tumbling with height above the pile
        vsubps  zmm0, zmm24, zmm26
        vmaxk   zmm0, zmm0, 0.0
        vmulk   zmm0, zmm0, 160.0
        vmulk   zmm1, zmm10, 40.0
        vaddps  zmm0, zmm0, zmm1
        call    vsincos
        vmovaps zmm15, zmm0
        vmovaps zmm16, zmm1
        LANE    zmm0, L_hx                      ; half vector lamp/camera at the plate's centre
        LANE    zmm1, L_hy
        LANE    zmm2, L_hz
        vmulk   zmm3, zmm12, 2.0
        vsubk   zmm3, zmm3, 1.0
        vabs    zmm3, zmm3                      ; facet z 0..1
        vmulps  zmm4, zmm3, zmm3
        vmovk   zmm5, 1.0
        vsubps  zmm4, zmm5, zmm4
        vmaxk   zmm4, zmm4, 0.0
        vsqrtps zmm4, zmm4
        vmulps  zmm0, zmm0, zmm15
        vfmadd231ps zmm0, zmm1, zmm16
        vmulps  zmm0, zmm0, zmm4
        vfmadd231ps zmm0, zmm2, zmm3
        vmaxk   zmm0, zmm0, 0.0
%rep 7
        vmulps  zmm0, zmm0, zmm0                ; ^128
%endrep
        vmulps  zmm0, zmm0, zmm29
        LANE    zmm1, L_glint
        vmulps  zmm15, zmm0, zmm1
        vcmpk   k2, zmm24, lt, -0.01
        opk3    vmulps, zmm15{k2}, zmm15, 0.10
        vmulk   zmm0, zmm24, 2.2
        call    vexp
        vmulps  zmm13{k2}, zmm13, zmm0
        vmulps  zmm15{k2}, zmm15, zmm0
        vmulps  zmm14{k2}, zmm14, zmm0
        ; grain colour: pale quartz, some amber, some rose, a few near black
        RND     zmm10, 0x0505
        RND     zmm11, 0x0606
        vmovk   zmm4, 0.80
        vmovk   zmm5, 0.70
        vmovk   zmm6, 0.55
        vmulk   zmm0, zmm11, 0.35
        vaddk   zmm0, zmm0, 0.75
        vmulps  zmm4, zmm4, zmm0
        vmulps  zmm5, zmm5, zmm0
        vmulps  zmm6, zmm6, zmm0
        vcmpk   k2, zmm10, gt, 0.72             ; amber
        vmovk   zmm0, 0.66
        vmovaps zmm4{k2}, zmm0
        vmovk   zmm0, 0.40
        vmovaps zmm5{k2}, zmm0
        vmovk   zmm0, 0.17
        vmovaps zmm6{k2}, zmm0
        vcmpk   k2, zmm10, gt, 0.90             ; garnet
        vmovk   zmm0, 0.34
        vmovaps zmm4{k2}, zmm0
        vmovk   zmm0, 0.10
        vmovaps zmm5{k2}, zmm0
        vmovk   zmm0, 0.07
        vmovaps zmm6{k2}, zmm0
        vcmpk   k2, zmm10, gt, 0.955            ; magnetite
        vmovk   zmm0, 0.03
        vmovaps zmm4{k2}, zmm0
        vmovaps zmm5{k2}, zmm0
        vmovaps zmm6{k2}, zmm0
        ; lamp falloff across the scene, warm key, cool fill
        LANE    zmm0, L_key
        vmulps  zmm13, zmm13, zmm0
        vmulps  zmm15, zmm15, zmm0
        LANE    zmm0, L_fill
        vmulps  zmm14, zmm14, zmm0
        LAMPF   zmm22, zmm23, zmm24, zmm0
        vmulps  zmm13, zmm13, zmm0
        vmulps  zmm15, zmm15, zmm0
        vmulk   zmm0, zmm13, 1.00
        vma231k zmm0, zmm14, 0.55
        vmulps  zmm0, zmm0, zmm4
        vma231k zmm0, zmm15, 1.00
        vmovaps [cr+rbx*4], zmm0
        vmulk   zmm0, zmm13, 0.66
        vma231k zmm0, zmm14, 0.75
        vmulps  zmm0, zmm0, zmm5
        vma231k zmm0, zmm15, 0.80
        vmovaps [cg+rbx*4], zmm0
        vmulk   zmm0, zmm13, 0.34
        vma231k zmm0, zmm14, 1.00
        vmulps  zmm0, zmm0, zmm6
        vma231k zmm0, zmm15, 0.55
        vmovaps [cb+rbx*4], zmm0
        add     ebx, 16
        cmp     ebx, r12d
        jb      .v
        ret
        section .rodata
        align 4
dg2:    dd DG-1
        section .text

; ---------------------------------------------------------------- one shutter/lens sample: every grain, z-buffered
; each grain is an ellipsoid with one flat facet; small ones are drawn with probability = their area, so 16 samples
; of a sub-pixel grain average to its true coverage.
sample: push    rbp
        mov     rbp, rsp
        sub     rsp, 64*20
        and     rsp, -64
        mov     r15, rsi                        ; thread
        mov     r14d, edi                       ; sample
        imul    rax, r15, PIX*4
        lea     r8, [zb]
        add     r8, rax
        lea     r9, [pb]
        add     r9, rax
        vmovk   zmm0, 1.0e9
        mov     ecx, PIX*4
.cl:    sub     ecx, 64
        vmovaps [r8+rcx], zmm0
        jnz     .cl
        ; shutter time 0..0.6 of a frame, stratified
        vcvtsi2ss xmm0, xmm0, r14d
        vcvtsi2ss xmm1, xmm1, [nsamp]
        vmovss  xmm2, [shut]
        vdivss  xmm2, xmm2, xmm1
        vbroadcastss zmm19, xmm0                ; sample index
        vbroadcastss zmm18, xmm2                ; shutter / samples
        imul    eax, r14d, 0x1f83d9ab
        vpbroadcastd zmm30, eax
        ; subpixel jitter of this sample (R2 sequence)
        vcvtsi2ss xmm0, xmm0, r14d
        vmulss  xmm1, xmm0, [r2a]
        vmulss  xmm2, xmm0, [r2b]
        vrndscaless xmm3, xmm1, xmm1, 9
        vsubss  xmm1, xmm1, xmm3
        vrndscaless xmm3, xmm2, xmm2, 9
        vsubss  xmm2, xmm2, xmm3
        vaddss  xmm1, xmm1, [rt_w2]
        vaddss  xmm2, xmm2, [rt_h2]
        vbroadcastss zmm28, xmm1                ; centre x + jitter
        vbroadcastss zmm29, xmm2
        vmovaps [rsp+384], zmm18                ; blob uses the whole register file: keep the sample's constants here
        vmovaps [rsp+448], zmm19
        vmovaps [rsp+512], zmm28
        vmovaps [rsp+576], zmm29
        vmovaps [rsp+640], zmm30
        xor     ebx, ebx
.v:     cmp     ebx, [nact]
        jae     .res
        vmovaps zmm18, [rsp+384]
        vmovaps zmm19, [rsp+448]
        vmovaps zmm28, [rsp+512]
        vmovaps zmm29, [rsp+576]
        vmovaps zmm30, [rsp+640]
        vpbroadcastd zmm0, ebx
        vpaddd  zmm0, zmm0, [rt_iotai]
        vpmulk  zmm0, zmm0, 0x3243f6a9
        vpaddd  zmm0, zmm0, zmm30
        call    vhashf
        vaddps  zmm20, zmm0, zmm19
        vmulps  zmm20, zmm20, zmm18
        vmovaps zmm0, [ox+rbx*4]
        vmovaps zmm1, [oy+rbx*4]
        vmovaps zmm2, [oz+rbx*4]
        vmovaps zmm3, [gx+rbx*4]
        vmovaps zmm4, [gy+rbx*4]
        vmovaps zmm5, [gz+rbx*4]
        vcmpk   k1, zmm5, gt, -5.5
        vsubps  zmm3, zmm3, zmm0
        vsubps  zmm4, zmm4, zmm1
        vsubps  zmm5, zmm5, zmm2
        vfmadd231ps zmm0, zmm3, zmm20
        vfmadd231ps zmm1, zmm4, zmm20
        vfmadd231ps zmm2, zmm5, zmm20
        vmovaps [rsp+896], zmm3
        vmovaps [rsp+960], zmm4
        vmovaps zmm21, zmm5
        LANE    zmm6, L_ex
        LANE    zmm7, L_ey
        LANE    zmm8, L_ez
        ; hidden by the plate? (only grains that have fallen past it)
        vcmpk   k2, zmm2, lt, -0.003
        kandw   k2, k2, k1
        kortestw k2, k2
        jz      .vis
        vsubps  zmm9, zmm8, zmm2
        vdivps  zmm9, zmm8, zmm9                ; t where the sight line crosses z=0
        vsubps  zmm10, zmm0, zmm6
        vfmadd213ps zmm10, zmm9, zmm6
        vsubps  zmm11, zmm1, zmm7
        vfmadd213ps zmm11, zmm9, zmm7
        vabs    zmm10, zmm10
        vabs    zmm11, zmm11
        vmaxps  zmm10, zmm10, zmm11
        vcmpk   k3{k2}, zmm10, lt, 1.0
        kandnw  k1, k3, k1
.vis:   vsubps  zmm0, zmm0, zmm6
        vsubps  zmm1, zmm1, zmm7
        vsubps  zmm2, zmm2, zmm8
%macro DOTL 2                                   ; %1 = p . lanes[%2..%2+2]
        LANE    %1, %2
        vmulps  %1, %1, zmm0
        LANE    zmm15, %2+1
        vfmadd231ps %1, zmm15, zmm1
        LANE    zmm15, %2+2
        vfmadd231ps %1, zmm15, zmm2
%endmacro
        DOTL    zmm9, L_rx
        DOTL    zmm10, L_ux
        DOTL    zmm11, L_fx
        LANE    zmm0, L_focus
        vmulk   zmm0, zmm0, 0.42                ; nothing nearer than this: it could only be a smear
        vcmpps  k1{k1}, zmm11, zmm0, 14
        ; thin lens: offset on the aperture, individual to the grain
        vpbroadcastd zmm0, ebx
        vpaddd  zmm31, zmm0, [rt_iotai]
        vpmulk  zmm31, zmm31, 0x9e3779b1
        vpaddd  zmm31, zmm31, zmm30
        ; (golden-angle spiral over the samples, started at the grain's own angle: a smooth disc of blur)
        vpbroadcastd zmm0, ebx
        vpaddd  zmm0, zmm0, [rt_iotai]
        vpmulk  zmm0, zmm0, 0x51ed270b
        call    vhashf
        vmovaps zmm12, zmm19
        vaddk   zmm12, zmm12, 0.5
        vma231k zmm0, zmm19, 0.61803399
        vmulk   zmm0, zmm0, 6.2831853
        call    vsincos
        vmulps  zmm12, zmm12, zmm18             ; (s+.5)/S * shutter
        vdivk   zmm12, zmm12, 0.6
        vsqrtps zmm12, zmm12
        LANE    zmm2, L_aperture
        vmulps  zmm12, zmm12, zmm2
        LANE    zmm3, L_focus
        vmovaps zmm4, zmm11
        vdivps  zmm4, zmm4, zmm3
        vsubk   zmm4, zmm4, 1.0                 ; z/focus - 1
        vmulps  zmm12, zmm12, zmm4
        vfmadd231ps zmm9, zmm12, zmm0
        vfmadd231ps zmm10, zmm12, zmm1
        LANE    zmm5, L_focal                   ; in half-heights
        vmulps  zmm5, zmm5, [rt_h2]{1to16}
        vdivps  zmm5, zmm5, zmm11               ; pixels per unit at this depth
        vfmadd213ps zmm9, zmm5, zmm28
        vfnmadd213ps zmm10, zmm5, zmm29
        vmulps  zmm12, zmm5, [gr+rbx*4]         ; radius in pixels
        ; in frame?
        vaddps  zmm0, zmm9, zmm12
        vcmpk   k1{k1}, zmm0, gt, 0.0
        vaddps  zmm0, zmm10, zmm12
        vcmpk   k1{k1}, zmm0, gt, 0.0
        vsubps  zmm0, zmm9, zmm12
        vcmpps  k1{k1}, zmm0, [f_w]{1to16}, 1
        vsubps  zmm0, zmm10, zmm12
        vcmpps  k1{k1}, zmm0, [f_h]{1to16}, 1
        ; fast? screen travel over the whole shutter, in pixels
        vmovaps zmm3, [rsp+896]
        vmovaps zmm4, [rsp+960]
        LANE    zmm0, L_rx
        vmulps  zmm0, zmm0, zmm3
        LANE    zmm1, L_rx+1
        vfmadd231ps zmm0, zmm1, zmm4
        LANE    zmm1, L_rx+2
        vfmadd231ps zmm0, zmm1, zmm21
        vmulps  zmm0, zmm0, zmm5
        vmulk   zmm0, zmm0, 0.6                 ; dx
        LANE    zmm2, L_ux
        vmulps  zmm2, zmm2, zmm3
        LANE    zmm1, L_ux+1
        vfmadd231ps zmm2, zmm1, zmm4
        LANE    zmm1, L_ux+2
        vfmadd231ps zmm2, zmm1, zmm21
        vmulps  zmm2, zmm2, zmm5
        vmulk   zmm2, zmm2, -0.6                ; dy (down)
        vmovaps [rsp+704], zmm0
        vmovaps [rsp+768], zmm2
        vmulps  zmm0, zmm0, zmm0
        vfmadd231ps zmm0, zmm2, zmm2
        vcmpk   k4{k1}, zmm0, gt, 49.0
        kandnw  k1, k4, k1
        vcmpk   k4{k4}, zmm12, lt, 5.0          ; (a grain passing right before the lens is only a smear: leave it out)
        cmp     r14d, 1                         ; the first two samples draw every streak (one per thread, half weight each)
        ja      .nostr
        kortestw k4, k4
        jz      .nostr
        vmovaps [rsp], zmm9
        vmovaps [rsp+64], zmm10
        vmovaps [rsp+192], zmm12
        vmovaps [rsp+832], zmm20
        vmovaps [rsp+1024], zmm11               ; (scalar code zeroes the upper lanes: keep what the dots still need)
        vmovaps [rsp+1088], zmm5
        kmovw   esi, k4
.str:   test    esi, esi
        jz      .strend
        tzcnt   edi, esi
        blsr    esi, esi
        call    streak
        jmp     .str
.strend:
        vmovaps zmm9, [rsp]
        vmovaps zmm10, [rsp+64]
        vmovaps zmm12, [rsp+192]
        vmovaps zmm11, [rsp+1024]
        vmovaps zmm5, [rsp+1088]
.nostr:
        ; tiny: keep with probability pi r^2 (then draw exactly one pixel)
        vmulps  zmm0, zmm12, zmm12
        vmulk   zmm0, zmm0, 3.14159
        RND     zmm13, 0x0c0c
        vcmpk   k2, zmm12, lt, 0.75
        vmulps  zmm0, zmm12, zmm12
        vmulk   zmm0, zmm0, 3.14159
        vcmpps  k3{k2}, zmm13, zmm0, 14
        kandnw  k1, k3, k1
        kortestw k1, k1
        jz      .nx
        ; pack colour: sqrt-coded 11 11 10 over 0..32
        vmovaps zmm0, [cr+rbx*4]
        vmulk   zmm0, zmm0, 0.03125
        vmovaps zmm1, [cg+rbx*4]
        vmulk   zmm1, zmm1, 0.03125
        vmovaps zmm2, [cb+rbx*4]
        vmulk   zmm2, zmm2, 0.03125
        vmink   zmm0, zmm0, 1.0
        vmink   zmm1, zmm1, 1.0
        vmink   zmm2, zmm2, 1.0
        vsqrtps zmm0, zmm0
        vsqrtps zmm1, zmm1
        vsqrtps zmm2, zmm2
        vmulk   zmm0, zmm0, 2047.0
        vmulk   zmm1, zmm1, 2047.0
        vmulk   zmm2, zmm2, 1023.0
        vcvtps2dq zmm0, zmm0
        vcvtps2dq zmm1, zmm1
        vcvtps2dq zmm2, zmm2
        vpslld  zmm0, zmm0, 21
        vpslld  zmm1, zmm1, 10
        vpord   zmm0, zmm0, zmm1
        vpord   zmm0, zmm0, zmm2
        vmovaps [rsp], zmm9
        vmovaps [rsp+64], zmm10
        vmovaps [rsp+128], zmm11
        vmovaps [rsp+192], zmm12
        vmovaps [rsp+256], zmm0
        vpbroadcastd zmm0, ebx
        vpaddd  zmm0, zmm0, [rt_iotai]
        vpmulk  zmm0, zmm0, 0x2545f491
        call    vhash
        vmovaps [rsp+320], zmm0
        kmovw   esi, k1
.g:     test    esi, esi
        jz      .nx
        tzcnt   edi, esi
        blsr    esi, esi
        vmovss  xmm3, [rsp+rdi*4+192]
        vucomiss xmm3, [s_big]
        jae     .big
        vcvttss2si eax, [rsp+rdi*4]
        vcvttss2si ecx, [rsp+rdi*4+64]
        cmp     eax, W
        jae     .g
        cmp     ecx, H
        jae     .g
        imul    ecx, ecx, W
        add     ecx, eax
        vmovss  xmm0, [rsp+rdi*4+128]
        vucomiss xmm0, [r8+rcx*4]
        jae     .g
        vmovss  [r8+rcx*4], xmm0
        mov     eax, [rsp+rdi*4+256]
        mov     [r9+rcx*4], eax
        jmp     .g
.big:   call    blob
        jmp     .g
.nx:    add     ebx, 16
        cmp     ebx, N
        jb      .v
.res:   ; ---- resolve this sample into the thread's accumulators
        imul    rax, r15, PIX*4
        lea     r10, [acR]
        add     r10, rax
        lea     r11, [acG]
        add     r11, rax
        lea     r12, [acB]
        add     r12, rax
        lea     r13, [acC]
        add     r13, rax
        xor     ecx, ecx
        vmovk   zmm10, 1.0
.r:     vmovaps zmm0, [r8+rcx]
        vcmpk   k1, zmm0, lt, 1.0e8
        kortestw k1, k1
        jz      .rn
        vmovdqa32 zmm1, [r9+rcx]
        vpsrld  zmm2, zmm1, 21
        vpsrld  zmm3, zmm1, 10
        vpandk  zmm3, zmm3, 0x7ff
        vpandk  zmm4, zmm1, 0x3ff
        vcvtdq2ps zmm2, zmm2
        vcvtdq2ps zmm3, zmm3
        vcvtdq2ps zmm4, zmm4
        vmulk   zmm2, zmm2, 0.0027634556        ; sqrt(32)/2047
        vmulk   zmm3, zmm3, 0.0027634556
        vmulk   zmm4, zmm4, 0.0055296711
        vmovaps zmm5, [r10+rcx]
        vfmadd231ps zmm5{k1}, zmm2, zmm2
        vmovaps [r10+rcx], zmm5
        vmovaps zmm5, [r11+rcx]
        vfmadd231ps zmm5{k1}, zmm3, zmm3
        vmovaps [r11+rcx], zmm5
        vmovaps zmm5, [r12+rcx]
        vfmadd231ps zmm5{k1}, zmm4, zmm4
        vmovaps [r12+rcx], zmm5
        vmovaps zmm5, [r13+rcx]
        vaddps  zmm5{k1}, zmm5, zmm10
        vmovaps [r13+rcx], zmm5
.rn:    add     ecx, 64
        cmp     ecx, PIX*4
        jb      .r
        mov     rsp, rbp
        pop     rbp
        ret
        section .rodata
        align 4
shut:   dd 0.6
r2a:    dd 0.7548776662
r2b:    dd 0.5698402910
s_big:  dd 0.75
        section .text
; a grain that crosses many pixels while the shutter is open: a line of light with the grain's own coverage, straight into
; the accumulators. edi = lane; frame at [rsp+8..] : x, y, r, dx, dy, t. r15 thread. keeps rbx rsi r8 r9 r14 r15
streak: push    rsi
        push    r12
        push    r13
%define FS rsp+32
        vmovss  xmm0, [FS+rdi*4]                ; x at this sample's moment
        vmovss  xmm1, [FS+rdi*4+64]
        vmovss  xmm2, [FS+rdi*4+192]            ; r
        vmovss  xmm3, [FS+rdi*4+704]            ; dx over the shutter
        vmovss  xmm4, [FS+rdi*4+768]
        vmovss  xmm5, [FS+rdi*4+832]            ; this sample's t (0..0.6): back up to the start of the streak
        vdivss  xmm5, xmm5, [shut]
        vfnmadd231ss xmm0, xmm3, xmm5
        vfnmadd231ss xmm1, xmm4, xmm5
        vmulss  xmm6, xmm3, xmm3
        vfmadd231ss xmm6, xmm4, xmm4
        vsqrtss xmm6, xmm6, xmm6                ; length
        vcvttss2si ecx, xmm6
        inc     ecx                             ; steps, about a pixel each
        cmp     ecx, 900
        jbe     .ok
        mov     ecx, 900
.ok:    vcvtsi2ss xmm7, xmm7, ecx
        vdivss  xmm3, xmm3, xmm7
        vdivss  xmm4, xmm4, xmm7
        ; coverage per step pixel: area / length, spread over width 2r (at least 1)
        vmulss  xmm8, xmm2, xmm2
        vmulss  xmm8, xmm8, [st_pi]
        vaddss  xmm9, xmm6, xmm2
        vdivss  xmm8, xmm8, xmm9
        vaddss  xmm9, xmm2, xmm2
        vcvttss2si r12d, xmm9
        test    r12d, r12d
        jnz     .w
        inc     r12d
.w:     cmp     r12d, 24
        jbe     .w2
        mov     r12d, 24
.w2:    vcvtsi2ss xmm9, xmm9, r12d
        vdivss  xmm8, xmm8, xmm9
        vminss  xmm8, xmm8, [rt_one]
        vcvtsi2ss xmm9, xmm9, [nsamp]
        vmulss  xmm8, xmm8, xmm9
        vmulss  xmm8, xmm8, [rt_half]           ; two samples share it
        lea     rax, [rbx+rdi]
        lea     r10, [cr]
        vmulss  xmm9, xmm8, [r10+rax*4]
        lea     r10, [cg]
        vmulss  xmm10, xmm8, [r10+rax*4]
        lea     r10, [cb]
        vmulss  xmm11, xmm8, [r10+rax*4]
        imul    r11, r15, PIX*4
        lea     r10, [acR]
        add     r11, r10
        ; widen across the minor axis: steep streaks (falling sand) widen in x
        shr     r12d, 1
.s:     vcvttss2si eax, xmm0
        vcvttss2si edx, xmm1
        cmp     edx, H
        jae     .ns
        imul    edx, edx, W
        mov     r13d, r12d
        neg     r13d
.wd:    lea     esi, [eax+r13d]
        cmp     esi, W
        jae     .nw
        add     esi, edx
        vaddss  xmm12, xmm9, [r11+rsi*4]
        vmovss  [r11+rsi*4], xmm12
        vaddss  xmm12, xmm10, [r11+rsi*4+PIX*8]
        vmovss  [r11+rsi*4+PIX*8], xmm12
        lea     r10, [r11+PIX*16]
        vaddss  xmm12, xmm11, [r10+rsi*4]
        vmovss  [r10+rsi*4], xmm12
        lea     r10, [r11+PIX*24]
        vaddss  xmm12, xmm8, [r10+rsi*4]
        vmovss  [r10+rsi*4], xmm12
.nw:    inc     r13d
        cmp     r13d, r12d
        jl      .wd
        test    r12d, r12d
        jnz     .ns
        cmp     eax, W
        jae     .ns
        lea     esi, [eax+edx]
        vaddss  xmm12, xmm9, [r11+rsi*4]
        vmovss  [r11+rsi*4], xmm12
        vaddss  xmm12, xmm10, [r11+rsi*4+PIX*8]
        vmovss  [r11+rsi*4+PIX*8], xmm12
        lea     r10, [r11+PIX*16]
        vaddss  xmm12, xmm11, [r10+rsi*4]
        vmovss  [r10+rsi*4], xmm12
        lea     r10, [r11+PIX*24]
        vaddss  xmm12, xmm8, [r10+rsi*4]
        vmovss  [r10+rsi*4], xmm12
.ns:    vaddss  xmm0, xmm0, xmm3
        vaddss  xmm1, xmm1, xmm4
        dec     ecx
        jnz     .s
        pop     r13
        pop     r12
        pop     rsi
        ret
        section .rodata
        align 4
st_pi:  dd 3.14159
        section .text
; a grain big enough to see: edi = lane in the frame at [rsp+8..] ; keeps rbx rsi rdi r8 r9 r14 r15
blob:   push    rsi
        push    rdi
        push    rbx
        push    r12
        push    r13
%define FR rsp+48
        vbroadcastss zmm8, [FR+rdi*4]           ; cx
        vbroadcastss zmm9, [FR+rdi*4+64]        ; cy
        vbroadcastss zmm10, [FR+rdi*4+128]      ; depth
        vmovss  xmm11, [FR+rdi*4+192]           ; r
        mov     r12d, [FR+rdi*4+256]            ; colour
        mov     r13d, [FR+rdi*4+320]            ; hash
        ; decode colour to linear, per grain
        mov     eax, r12d
        shr     eax, 21
        vcvtsi2ss xmm12, xmm12, eax
        mov     eax, r12d
        shr     eax, 10
        and     eax, 0x7ff
        vcvtsi2ss xmm13, xmm13, eax
        and     r12d, 0x3ff
        vcvtsi2ss xmm14, xmm14, r12d
        vbroadcastss zmm12, xmm12
        vbroadcastss zmm13, xmm13
        vbroadcastss zmm14, xmm14
        ; shape: q = x^2 + y^2 + e (x c + y s)^2 , facet direction from the hash
        movzx   eax, r13b
        vcvtsi2ss xmm0, xmm0, eax
        vmulss  xmm0, xmm0, [b_ang]
        vbroadcastss zmm0, xmm0
        call    vsincos
        vmovaps zmm15, zmm1                     ; c
        vmovaps zmm16, zmm0                     ; s
        mov     eax, r13d
        shr     eax, 8
        and     eax, 0xff
        vcvtsi2ss xmm0, xmm0, eax
        vmulss  xmm0, xmm0, [b_elong]
        vbroadcastss zmm17, xmm0                ; e 0..0.9
        mov     eax, r13d
        shr     eax, 16
        and     eax, 0xff
        vcvtsi2ss xmm0, xmm0, eax
        vmulss  xmm0, xmm0, [b_ang]
        vbroadcastss zmm0, xmm0
        call    vsincos
        vmulk   zmm18, zmm0, 0.55               ; facet x, y  (z = 0.835)
        vmulk   zmm19, zmm1, 0.55
        mov     rax, [lane_ptr]
        vbroadcastss zmm21, [rax+L_cx*4]        ; lamp in camera space
        vbroadcastss zmm22, [rax+L_cy*4]
        vbroadcastss zmm23, [rax+L_cz*4]
        vmovss  xmm0, [rt_one]
        vdivss  xmm0, xmm0, xmm11
        vbroadcastss zmm24, xmm0                ; 1/r
        vbroadcastss zmm25, xmm11
        ; bounds
        vsubss  xmm0, xmm9, xmm11
        vcvttss2si ecx, xmm0
        xor     eax, eax
        test    ecx, ecx
        cmovs   ecx, eax
        vaddss  xmm0, xmm9, xmm11
        vcvttss2si edx, xmm0
        cmp     edx, H-1
        jle     .hy
        mov     edx, H-1
.hy:    vsubss  xmm0, xmm8, xmm11
        vcvttss2si r10d, xmm0
        test    r10d, r10d
        cmovs   r10d, eax
        vaddss  xmm0, xmm8, xmm11
        vcvttss2si r11d, xmm0
        cmp     r11d, W-1
        jle     .hx
        mov     r11d, W-1
.hx:    cmp     r10d, r11d
        jg      .done
.y:     cmp     ecx, edx
        jg      .done
        vcvtsi2ss xmm0, xmm0, ecx
        vaddss  xmm0, xmm0, [rt_half]
        vsubss  xmm0, xmm0, xmm9
        vbroadcastss zmm26, xmm0
        vmulps  zmm26, zmm26, zmm24             ; y/r
        mov     ebx, r10d
.x:     vpbroadcastd zmm0, ebx
        vpaddd  zmm0, zmm0, [rt_iotai]
        vpbroadcastd zmm1, r11d
        vpcmpled k1, zmm0, zmm1
        vcvtdq2ps zmm0, zmm0
        vaddk   zmm0, zmm0, 0.5
        vsubps  zmm0, zmm0, zmm8
        vmulps  zmm27, zmm0, zmm24              ; x/r
        vmulps  zmm0, zmm27, zmm15
        vfmadd231ps zmm0, zmm26, zmm16
        vmulps  zmm1, zmm27, zmm27
        vfmadd231ps zmm1, zmm26, zmm26
        vmulps  zmm2, zmm0, zmm0
        vfmadd231ps zmm1, zmm2, zmm17           ; q
        vcmpk   k1{k1}, zmm1, lt, 1.0
        kortestw k1, k1
        jz      .n
        vmovk   zmm2, 1.0
        vsubps  zmm2, zmm2, zmm1
        vsqrtps zmm28, zmm2                     ; nz
        ; depth test: nearer by nz*r
        imul    eax, ecx, W
        add     eax, ebx
        vmulps  zmm3, zmm28, [b_rz]{1to16}
        vsubps  zmm3, zmm10, zmm3
        vcmpps  k1{k1}, zmm3, [r8+rax*4], 1
        kortestw k1, k1
        jz      .n
        ; flat facet where the surface leans its way
        vmulps  zmm4, zmm27, zmm18
        vfmadd231ps zmm4, zmm26, zmm19
        vma231k zmm4, zmm28, 0.835
        vcmpk   k2, zmm4, gt, 0.80
        vmovaps zmm5, zmm27
        vmovaps zmm6, zmm26
        vmovaps zmm7, zmm28
        vmovaps zmm5{k2}, zmm18
        vmovaps zmm6{k2}, zmm19
        vmovk   zmm0, 0.835
        vmovaps zmm7{k2}, zmm0
        vmulps  zmm4, zmm27, zmm19
        vfnmadd231ps zmm4, zmm26, zmm18
        vmulk   zmm4, zmm4, 1.45
        vma231k zmm4, zmm28, 0.60
        vcmpk   k3, zmm4, gt, 0.80
        vmulk   zmm0, zmm19, 1.45
        vmovaps zmm5{k3}, zmm0
        vmulk   zmm0, zmm18, -1.45
        vmovaps zmm6{k3}, zmm0
        vmovk   zmm0, 0.60
        vmovaps zmm7{k3}, zmm0
        ; light: camera-space lamp; y on screen points down
        vmulps  zmm0, zmm5, zmm21
        vfnmadd231ps zmm0, zmm6, zmm22
        vfmadd231ps zmm0, zmm7, zmm23
        vmovaps zmm1, zmm0
        vmulk   zmm0, zmm0, 0.95
        vaddk   zmm0, zmm0, 0.50
        vmaxk   zmm0, zmm0, 0.08
        ; quartz: light that entered comes out the far side
        vmovk   zmm2, 1.0
        vsubps  zmm2, zmm2, zmm28
        vmulps  zmm2, zmm2, zmm2
        vmaxk   zmm4, zmm1, -1.0
        vmovk   zmm3, 0.5
        vfnmadd231ps zmm3, zmm4, [b_tr]{1to16}
        vmulps  zmm2, zmm2, zmm3
        vma231k zmm0, zmm2, 0.30
        ; sharp highlight
        vmaxk   zmm1, zmm1, 0.0
        vmulps  zmm1, zmm1, zmm1
        vmulps  zmm1, zmm1, zmm1
        vmulps  zmm1, zmm1, zmm1
        vmulps  zmm1, zmm1, zmm1
        vma231k zmm0, zmm1, 0.7
        vsqrtps zmm0, zmm0                      ; colour is sqrt-coded
        vmulps  zmm4, zmm12, zmm0
        vmulps  zmm5, zmm13, zmm0
        vmulps  zmm6, zmm14, zmm0
        vmink   zmm4, zmm4, 2047.0
        vmink   zmm5, zmm5, 2047.0
        vmink   zmm6, zmm6, 1023.0
        vcvtps2dq zmm4, zmm4
        vcvtps2dq zmm5, zmm5
        vcvtps2dq zmm6, zmm6
        vpslld  zmm4, zmm4, 21
        vpslld  zmm5, zmm5, 10
        vpord   zmm4, zmm4, zmm5
        vpord   zmm4, zmm4, zmm6
        vmulps  zmm3, zmm28, [b_rz]{1to16}
        vsubps  zmm3, zmm10, zmm3
        vmovups [r8+rax*4]{k1}, zmm3
        vmovdqu32 [r9+rax*4]{k1}, zmm4
.n:     add     ebx, 16
        cmp     ebx, r11d
        jle     .x
        inc     ecx
        jmp     .y
.done:  pop     r13
        pop     r12
        pop     rbx
        pop     rdi
        pop     rsi
        ret
        section .rodata
        align 4
b_ang:  dd 0.0245437
b_elong: dd 0.0070
b_rz:   dd 0.0013
b_tr:   dd 0.5
        section .text

; ---------------------------------------------------------------- the plate itself, and the composite
; blackened steel, finely brushed. Where it vibrates its slope trembles faster than any eye: the reflected lamp smears
; there, so the highlight shows the motion the sand has fled from.
plate:  mov     r12d, edi
        imul    r13, rdi, W*4
        vcvtsi2ss xmm0, xmm0, edi
        vaddss  xmm0, xmm0, [rt_half]
        vmovss  xmm1, [rt_h2]
        vsubss  xmm0, xmm1, xmm0
        vdivss  xmm0, xmm0, xmm1
        vbroadcastss zmm20, xmm0                ; screen y, up
        LANE    zmm0, L_focal
        vdivps  zmm20, zmm20, zmm0
        xor     ebp, ebp
.x:     vpbroadcastd zmm0, ebp
        vpaddd  zmm0, zmm0, [rt_iotai]
        vcvtdq2ps zmm0, zmm0
        vaddk   zmm0, zmm0, 0.5
        vsubps  zmm0, zmm0, [rt_w2]{1to16}
        vdivps  zmm0, zmm0, [rt_h2]{1to16}
        LANE    zmm1, L_focal
        vdivps  zmm21, zmm0, zmm1
        ; ray
%macro RAYC 2
        LANE    %1, L_rx+%2
        vmulps  %1, %1, zmm21
        LANE    zmm2, L_ux+%2
        vfmadd231ps %1, zmm2, zmm20
        LANE    zmm2, L_fx+%2
        vaddps  %1, %1, zmm2
%endmacro
        RAYC    zmm22, 0
        RAYC    zmm23, 1
        RAYC    zmm24, 2
        vpxord  zmm16, zmm16, zmm16             ; r g b
        vpxord  zmm17, zmm17, zmm17
        vpxord  zmm18, zmm18, zmm18
        vcmpk   k1, zmm24, lt, -1.0e-4
        LANE    zmm0, L_ez
        vdivps  zmm0, zmm0, zmm24
        vneg    zmm25, zmm0                     ; t
        LANE    zmm26, L_ex
        vfmadd231ps zmm26, zmm22, zmm25
        LANE    zmm27, L_ey
        vfmadd231ps zmm27, zmm23, zmm25
        vabs    zmm0, zmm26
        vabs    zmm1, zmm27
        vmaxps  zmm19, zmm0, zmm1
        vcmpk   k1{k1}, zmm19, lt, 1.004
        kortestw k1, k1
        jz      .comp
        ; edge antialias over one pixel footprint
        LANE    zmm2, L_focal
        vmulps  zmm2, zmm2, [rt_h2]{1to16}
        vdivps  zmm2, zmm2, zmm25               ; px per unit
        vmovk   zmm3, 1.0
        vsubps  zmm3, zmm3, zmm19
        vmulps  zmm3, zmm3, zmm2
        vaddk   zmm3, zmm3, 0.5
        vsat    zmm3
        vmovaps zmm19, zmm3
        ; vibration envelope and shadow under this pixel
        vaddk   zmm0, zmm26, 1.0
        vmulk   zmm0, zmm0, 256.0
        vsubk   zmm0, zmm0, 0.5
        vaddk   zmm1, zmm27, 1.0
        vmulk   zmm1, zmm1, 256.0
        vsubk   zmm1, zmm1, 0.5
        lea     rsi, [fA]
        mov     ecx, FG
        mov     edx, FG
        call    tex2d
        vmovaps zmm28, zmm0                     ; A
        vaddk   zmm0, zmm26, 1.0
        vmulk   zmm0, zmm0, 512.0
        vaddk   zmm1, zmm27, 1.0
        vmulk   zmm1, zmm1, 512.0
        lea     rsi, [shad]
        mov     ecx, DG
        mov     edx, DG
        call    tex2d
        vmulk   zmm0, zmm0, -0.85
        call    vexp
        vmovaps zmm29, zmm0                     ; light reaching the steel
        ; brushed grain: noise stretched along x, two scales, plus scratches
        vmulk   zmm0, zmm26, 3.0
        vmulk   zmm1, zmm27, 420.0
        call    n2
        vmovaps zmm30, zmm0
        vmulk   zmm0, zmm26, 11.0
        vmulk   zmm1, zmm27, 1400.0
        call    n2
        vma231k zmm30, zmm0, 0.7
        ; view and half vectors
        vmovaps zmm0, zmm22
        vmovaps zmm1, zmm23
        vmovaps zmm2, zmm24
        call    vnorm3
        vmovaps zmm22, zmm0
        vmovaps zmm23, zmm1
        vmovaps zmm24, zmm2
        ; lamp: a point from here (position lanes), so the highlight is local
        LANE    zmm3, L_px
        vsubps  zmm3, zmm3, zmm26
        LANE    zmm4, L_py
        vsubps  zmm4, zmm4, zmm27
        LANE    zmm5, L_pz
        vmovaps zmm0, zmm3
        vmovaps zmm1, zmm4
        vmovaps zmm2, zmm5
        vmulps  zmm8, zmm0, zmm0
        vfmadd231ps zmm8, zmm1, zmm1
        vfmadd231ps zmm8, zmm2, zmm2            ; d^2
        call    vnorm3
        vmovaps zmm9, zmm2                      ; n.l
        vsubps  zmm10, zmm0, zmm22              ; h = l - v
        vsubps  zmm11, zmm1, zmm23
        vsubps  zmm12, zmm2, zmm24
        vdivps  zmm10, zmm10, zmm12             ; slopes
        vdivps  zmm11, zmm11, zmm12
        ; roughness: along the brushing tight, across it wide; vibration adds to both
        vmulk   zmm13, zmm28, 0.10
        vmulps  zmm13, zmm13, zmm13
        LANE    zmm0, L_drive
        vmulps  zmm13, zmm13, zmm0
        vmulps  zmm13, zmm13, zmm0
        vma231k zmm11, zmm30, 0.030
        vmovk   zmm14, 0.0045
        vaddps  zmm14, zmm14, zmm13             ; ax^2
        vmovk   zmm15, 0.060
        vaddps  zmm15, zmm15, zmm13             ; ay^2
        vmulps  zmm0, zmm10, zmm10
        vdivps  zmm0, zmm0, zmm14
        vmulps  zmm1, zmm11, zmm11
        vdivps  zmm1, zmm1, zmm15
        vaddps  zmm0, zmm0, zmm1
        vneg    zmm0, zmm0
        call    vexp
        vmulps  zmm1, zmm14, zmm15
        vsqrtps zmm1, zmm1
        vdivps  zmm0, zmm0, zmm1
        vmulk   zmm0, zmm0, 0.0075              ; spec
        vmulk   zmm1, zmm30, 0.35
        vaddk   zmm1, zmm1, 1.0
        vmulps  zmm0, zmm0, zmm1
        ; diffuse bit of the oxide
        vma231k zmm0, zmm9, 0.0075
        LANE    zmm1, L_key
        vmulps  zmm0, zmm0, zmm1
        vmulps  zmm0, zmm0, zmm29
        LAMPF   zmm26, zmm27, [rt_zero]{1to16}, zmm1
        vmulps  zmm0, zmm0, zmm1
        LANE    zmm2, L_fill
        vmulk   zmm2, zmm2, 0.034
        vmulk   zmm16, zmm0, 1.00
        vma231k zmm16, zmm2, 0.6
        vmulk   zmm17, zmm0, 0.77
        vma231k zmm17, zmm2, 1.0
        vmulk   zmm18, zmm0, 0.54
        vma231k zmm18, zmm2, 1.7
        vmulps  zmm16{k1}{z}, zmm16, zmm19
        vmulps  zmm17{k1}{z}, zmm17, zmm19
        vmulps  zmm18{k1}{z}, zmm18, zmm19
.comp:  ; grains over plate
        lea     r8, [acC]
        add     r8, r13
        vmovaps zmm0, [r8+rbp*4]
        vaddps  zmm0, zmm0, [r8+rbp*4+PIX*4]
        vcvtsi2ss xmm1, xmm1, [nsamp]
        vmovss  xmm2, [rt_one]
        vdivss  xmm2, xmm2, xmm1
        vbroadcastss zmm2, xmm2
        vmulps  zmm0, zmm0, zmm2
        vmovk   zmm1, 1.0
        vsubps  zmm1, zmm1, zmm0
        vmaxk   zmm1, zmm1, 0.0
%macro CMPS 3
        lea     r8, [%1]
        add     r8, r13
        vmovaps zmm3, [r8+rbp*4]
        vaddps  zmm3, zmm3, [r8+rbp*4+PIX*4]
        vmulps  zmm3, zmm3, zmm2
        vfmadd231ps zmm3, %3, zmm1
        lea     r8, [%2]
        add     r8, r13
        vmovaps [r8+rbp*4], zmm3
%endmacro
        CMPS    acR, fbR, zmm16
        CMPS    acG, fbG, zmm17
        CMPS    acB, fbB, zmm18
        add     ebp, 16
        cmp     ebp, W
        jb      .x
        ret

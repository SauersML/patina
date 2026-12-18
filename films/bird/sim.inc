; sim.inc - the flock. State A (ax..aid) is integrated each frame from B, a copy of A sorted by grid cell.
%define N       98304
%define NC      (64*128*128)            ; hashed grid, 2 m cells: y 6 bits, z 7 bits, x 7 bits (period 256 m; the seams are kept away from home)
%define DT      0.0333333333
%define NARR    12
%define CH      256
        section .bss
        alignb 64
%macro ARR 1
qA%1:   resd N+32
qB%1:   resd N+32
%endmacro
        ARR x
        ARR y
        ARR z
        ARR vx
        ARR vy
        ARR vz
        ARR nx                          ; the wings' normal
        ARR ny
        ARR nz
        ARR r                           ; how far it must look to see about seven others
        ARR ph                          ; wing beat
        ARR id
%define ASTR    ((N+32)*8)              ; from one A array to the next
akey:   resd N+32
bkey:   resd N+32
aord:   resd N+32
        resd 16
cst:    resd NC+80
nb:     resd 1
born:   resd 1
        alignb 64
lsum:   resb (CH+16)*4*10*MAXT          ; per-thread neighbour sums: n, cent, sep, vel
        alignb 64
rho:    resd 64*32*64+64                ; birds per m^3 on a 4 m grid, hashed like the fine one
rho2:   resd 64*32*64+64
tkn:    resd 16                         ; 1/|AB|^2 per spine segment
        section .text
%macro VB 2                             ; zmm = lane, r15 = lane_ptr
        vbroadcastss %1, [r15+(%2)*4]
%endmacro
; ---------------------------------------------------------------------------------------------- one step
sim_step:
        mov     r15, [lane_ptr]
        ; ---- newcomers arrive in loose bands from the edges of the sky
        vcvttss2si r12d, [r15+L_nact*4]
        cmp     r12d, N
        jle     .n0
        mov     r12d, N
.n0:    mov     ebx, [born]
        mov     r13d, [nb]
.spawn: cmp     ebx, r12d
        jge     .sdone
        vpbroadcastd zmm0, ebx
        vpaddd  zmm0, zmm0, [rt_iotai]
        vpslld  zmm1, zmm0, 28                  ; lanes: 16 numbers for one bird
        vpbroadcastd zmm0, ebx
        vpmulk  zmm0, zmm0, 0x9e3779b1
        vpaddd  zmm0, zmm0, [rt_iotai]
        call    vhashf
        sub     rsp, 64
        vmovups [rsp], zmm0
%macro SPN 5                                    ; array, lane centre, random slot, scale, squash
        vmovss  xmm0, [rsp+%3*4]
        vaddss  xmm0, xmm0, [rsp+%3*4+16]
        vsubss  xmm0, xmm0, [rt_one]
        vmulss  xmm0, xmm0, [r15+L_SR*4]
        vmulss  xmm0, xmm0, [%5]
        vaddss  xmm0, xmm0, [r15+%2*4]
        vmovss  [%1+r13*4], xmm0
%endmacro
        SPN     qAx, L_SX, 0, 0, k_1p5
        SPN     qAy, L_SY, 1, 0, k_p35
        SPN     qAz, L_SZ, 2, 0, k_1p0
        vmovss  xmm0, [r15+L_SV*4]
        vmovss  [qAvx+r13*4], xmm0
        vmovss  xmm0, [rsp+3*4]
        vsubss  xmm0, xmm0, [rt_half]
        vaddss  xmm0, xmm0, [r15+L_SVY*4]
        vmovss  [qAvy+r13*4], xmm0
        vaddss  xmm0, xmm0, [r15+L_SVZ*4]
        vsubss  xmm0, xmm0, [r15+L_SVY*4]
        vmovss  [qAvz+r13*4], xmm0
        mov     dword [qAnx+r13*4], 0
        mov     dword [qAny+r13*4], 0x3f800000
        mov     dword [qAnz+r13*4], 0
        mov     dword [qAr+r13*4], 0x3f800000
        vmovss  xmm0, [rsp+7*4]
        vmovss  [qAph+r13*4], xmm0
        vmovss  xmm0, [rsp+8*4]
        vmovss  [qAid+r13*4], xmm0
        add     rsp, 64
        inc     ebx
        inc     r13d
        jmp     .spawn
.sdone: mov     [born], ebx
        mov     [nb], r13d
        test    r13d, r13d
        jz      .ret
        ; ---- cell keys
        PFOR    key_chunk, (N/4096)
        ; ---- counting sort (cs[k] = first bird of cell k when done)
        vpxord  zmm0, zmm0, zmm0
        xor     eax, eax
.clr:   vmovdqu32 [cst+rax*4], zmm0
        add     eax, 16
        cmp     eax, NC+16
        jb      .clr
        mov     ecx, [nb]
        xor     eax, eax
.hist:  mov     edx, [akey+rax*4]
        inc     dword [cst+rdx*4+8]
        inc     eax
        cmp     eax, ecx
        jb      .hist
        xor     eax, eax
        xor     edx, edx
.pre:   add     edx, [cst+rax*4]
        mov     [cst+rax*4], edx
        add     edx, [cst+rax*4+4]
        mov     [cst+rax*4+4], edx
        add     eax, 2
        cmp     eax, NC+2
        jb      .pre
        xor     eax, eax
.place: mov     edx, [akey+rax*4]
        mov     esi, [cst+rdx*4+4]
        inc     dword [cst+rdx*4+4]
        mov     [aord+rsi*4], eax
        inc     eax
        cmp     eax, ecx
        jb      .place
        PFOR    gather_arr, NARR+1
        mov     eax, [cst+NC*4]                  ; the dead sorted last
        mov     [nb], eax
        PFOR    rho_slab, 32
        PFOR    rho_bz, 32
        PFOR    rho_by, 64
        ; ---- spine segments
        xor     ecx, ecx
        mov     r15, [lane_ptr]
.seg:   vmovss  xmm0, [r15+(L_NX0+1)*4+rcx*4]
        vsubss  xmm0, xmm0, [r15+L_NX0*4+rcx*4]
        vmovss  xmm1, [r15+(L_NY0+1)*4+rcx*4]
        vsubss  xmm1, xmm1, [r15+L_NY0*4+rcx*4]
        vmovss  xmm2, [r15+(L_NZ0+1)*4+rcx*4]
        vsubss  xmm2, xmm2, [r15+L_NZ0*4+rcx*4]
        vmulss  xmm0, xmm0, xmm0
        vfmadd231ss xmm0, xmm1, xmm1
        vfmadd231ss xmm0, xmm2, xmm2
        vaddss  xmm0, xmm0, [k_eps]
        vmovss  xmm1, [rt_one]
        vdivss  xmm1, xmm1, xmm0
        vmovss  [tkn+rcx*4], xmm1
        inc     ecx
        cmp     ecx, 7
        jb      .seg
        mov     esi, [nb]
        add     esi, CH-1
        shr     esi, 8
        jz      .ret
        lea     rdi, [flock_chunk]
        call    rt_pfor
.ret:   ret

key_chunk:
        shl     edi, 12
        mov     ebx, edi
        lea     r12d, [rdi+4096]
        mov     eax, [nb]
        cmp     r12d, eax
        cmova   r12d, eax
        vmovk   zmm20, 0.5
.l:     cmp     ebx, r12d
        jae     .e
        vmovups zmm0, [qAx+rbx*4]
        vaddk   zmm0, zmm0, 128.0
        vmulps  zmm0, zmm0, zmm20
        vrndscaleps zmm0, zmm0, 9
        vcvtps2dq zmm0, zmm0
        vpandk  zmm0, zmm0, 127
        vmovups zmm1, [qAz+rbx*4]
        vsubk   zmm1, zmm1, 202.0
        vmulps  zmm1, zmm1, zmm20
        vrndscaleps zmm1, zmm1, 9
        vcvtps2dq zmm1, zmm1
        vpandk  zmm1, zmm1, 127
        vpslld  zmm1, zmm1, 7
        vpord   zmm0, zmm0, zmm1
        vmovups zmm2, [qAy+rbx*4]
        vcmpk   k1, zmm2, lt, -500.0
        vmulps  zmm2, zmm2, zmm20
        vrndscaleps zmm2, zmm2, 9
        vcvtps2dq zmm2, zmm2
        vpandk  zmm2, zmm2, 63
        vpslld  zmm2, zmm2, 14
        vpord   zmm0, zmm0, zmm2
        mov     eax, NC
        vpbroadcastd zmm0{k1}, eax
        vmovdqu32 [akey+rbx*4], zmm0
        add     ebx, 16
        jmp     .l
.e:     ret

rho_slab:                                       ; edi = y: count eight fine cells, blur along x
        mov     r8d, edi
        shl     r8d, 15                         ; fine row y*2, z = 0
        mov     r9d, edi
        shl     r9d, 12
        lea     r9, [rho2+r9*4]
        xor     esi, esi
.z:     xor     ecx, ecx
.x:     lea     edx, [r8+rcx*2]
%macro CC 1
        mov     r10d, [cst+rdx*4+(%1)*4+8]
        sub     r10d, [cst+rdx*4+(%1)*4]
%endmacro
        CC      0
        mov     eax, r10d
        CC      128
        add     eax, r10d
        CC      16384
        add     eax, r10d
        CC      16512
        add     eax, r10d
        vcvtsi2ss xmm0, xmm0, eax
        vmulss  xmm0, xmm0, [k_i64]
        vmovss  [r9+rcx*4], xmm0
        inc     ecx
        cmp     ecx, 64
        jb      .x
        ; blur x in place (periodic)
        vmovss  xmm1, [r9+63*4]
        vmovss  xmm4, [r9]
        xor     ecx, ecx
.bx:    vmovss  xmm2, [r9+rcx*4]
        lea     eax, [rcx+1]
        and     eax, 63
        vmovss  xmm3, [r9+rax*4]
        cmp     ecx, 63
        jne     .bn
        vmovaps xmm3, xmm4
.bn:    vaddss  xmm0, xmm1, xmm3
        vfmadd231ss xmm0, xmm2, [rt_two]
        vmulss  xmm0, xmm0, [k_q25]
        vmovss  [r9+rcx*4], xmm0
        vmovaps xmm1, xmm2
        inc     ecx
        cmp     ecx, 64
        jb      .bx
        add     r9, 256
        add     r8d, 256
        inc     esi
        cmp     esi, 64
        jb      .z
        ret
rho_bz: shl     edi, 14                         ; rho = blur of rho2 along z, one y
        lea     rsi, [rho2+rdi]
        lea     rdi, [rho+rdi]
        xor     ecx, ecx
.l:     lea     eax, [ecx-256]
        and     eax, 16383
        lea     edx, [ecx+256]
        and     edx, 16383
%assign q 0
%rep 4
        vmovaps zmm0, [rsi+rax+q*64]
        vaddps  zmm0, zmm0, [rsi+rdx+q*64]
        vmovaps zmm1, [rsi+rcx+q*64]
        vaddps  zmm1, zmm1, zmm1
        vaddps  zmm0, zmm0, zmm1
        vmulk   zmm0, zmm0, 0.25
        vmovaps [rdi+rcx+q*64], zmm0
%assign q q+1
%endrep
        add     ecx, 256
        cmp     ecx, 16384
        jb      .l
        ret
rho_by: shl     edi, 8                          ; and along y, in place, one z
        lea     rsi, [rho+rdi]
        mov     edx, 4
.c:     vmovaps zmm1, [rsi]                     ; below
        xor     ecx, ecx
.l:     vmovaps zmm2, [rsi+rcx]
        vmovaps zmm3, zmm2
        cmp     ecx, 31*16384
        je      .t
        vmovaps zmm3, [rsi+rcx+16384]
.t:     vaddps  zmm0, zmm1, zmm3
        vaddps  zmm0, zmm0, zmm2
        vaddps  zmm0, zmm0, zmm2
        vmulk   zmm0, zmm0, 0.25
        vmovaps [rsi+rcx], zmm0
        vmovaps zmm1, zmm2
        add     ecx, 16384
        cmp     ecx, 32*16384
        jb      .l
        add     rsi, 64
        dec     edx
        jnz     .c
        ret

gather_arr:                                     ; edi = array
        mov     ecx, [nb]
        xor     eax, eax
        cmp     edi, NARR
        jae     .key
        imul    rdi, rdi, ASTR
        lea     rsi, [qAx+rdi]
        lea     rdx, [qBx+rdi]
        jmp     .g
.key:   lea     rsi, [akey]
        lea     rdx, [bkey]
.g:     vmovdqu32 zmm1, [aord+rax*4]
        kxnorw  k1, k1, k1
        vgatherdps zmm0{k1}, [rsi+zmm1*4]
        vmovups [rdx+rax*4], zmm0
        add     eax, 16
        cmp     eax, ecx
        jb      .g
        ret

%macro HSUM 2                                   ; [mem] = sum of zmm %2 (clobbers zmm0, zmm1)
        vextractf64x4 ymm0, %2, 1
        vaddps  ymm0, ymm0, %2_y
        vextractf128 xmm1, ymm0, 1
        vaddps  xmm0, xmm0, xmm1
        vhaddps xmm0, xmm0, xmm0
        vhaddps xmm0, xmm0, xmm0
        vmovss  %1, xmm0
%endmacro
%assign q 0
%rep 32
%xdefine zmm%[q]_y ymm%[q]
%assign q q+1
%endrep

; one chunk of birds: look round (scalar over birds, 16 neighbours at a time), then steer and fly (16 birds at a time)
flock_chunk:
        shl     edi, 8
        mov     ebx, edi
        mov     ebp, edi                        ; first
        lea     r12d, [rdi+CH]
        mov     eax, [nb]
        cmp     r12d, eax
        cmova   r12d, eax
        imul    r14, rsi, (CH+16)*4*10
        lea     r14, [lsum+r14]
        sub     rsp, 64+9*8+56
        mov     r13d, -1
        mov     r15, [lane_ptr]
        VB      zmm29, L_rsep
        vmovk   zmm30, 1.0
        vmovk   zmm31, 1.0e-6
.bird:  cmp     ebx, r12d
        jae     .fly
        mov     eax, [bkey+rbx*4]
        cmp     eax, r13d
        je      .same
        mov     r13d, eax                       ; a new cell: list the nine rows of three cells round it
        xor     ecx, ecx
        mov     edi, -1
.ry:    mov     esi, -1
.rz:    mov     edx, eax
        shr     edx, 14
        add     edx, edi
        and     edx, 63
        shl     edx, 7
        mov     r8d, eax
        shr     r8d, 7
        add     r8d, esi
        and     r8d, 127
        or      edx, r8d
        shl     edx, 7
        mov     r8d, eax
        and     r8d, 127
        add     edx, r8d
        mov     r9d, [cst+rdx*4-4]
        mov     r10d, [cst+rdx*4+8]
        mov     r8d, r10d
        sub     r8d, r9d
        jle     .no
        cmp     r8d, 192                        ; a crush: enough is enough
        jle     .ok
        lea     r10d, [r9+192]
.ok:    mov     [rsp+64+rcx*8], r9d
        mov     [rsp+64+rcx*8+4], r10d
        inc     ecx
.no:    inc     esi
        cmp     esi, 1
        jle     .rz
        inc     edi
        cmp     edi, 1
        jle     .ry
        mov     [rsp], ecx
.same:  vbroadcastss zmm16, [qBx+rbx*4]
        vbroadcastss zmm17, [qBy+rbx*4]
        vbroadcastss zmm18, [qBz+rbx*4]
        vbroadcastss zmm19, [qBr+rbx*4]
        vrcp14ps zmm14, zmm19
        VB      zmm13, L_kcom
        vmulps  zmm19, zmm19, zmm19
        vpxord  zmm15, zmm15, zmm15
%assign q 20
%rep 9
        vpxord  zmm%[q], zmm%[q], zmm%[q]
%assign q q+1
%endrep
        mov     ecx, [rsp]
        jmp     .rows
.row:   mov     eax, [rsp+64+rcx*8]
        mov     edx, [rsp+64+rcx*8+4]
.j:     mov     r8d, edx
        sub     r8d, eax
        mov     r9d, 0xffff
        cmp     r8d, 16
        jge     .full
        bzhi    r9d, r9d, r8d
.full:  kmovw   k2, r9d
        vmovups zmm0, [qBx+rax*4]
        vmovups zmm1, [qBy+rax*4]
        vmovups zmm2, [qBz+rax*4]
        vsubps  zmm0, zmm0, zmm16
        vsubps  zmm1, zmm1, zmm17
        vsubps  zmm2, zmm2, zmm18
        vmulps  zmm3, zmm0, zmm0
        vfmadd231ps zmm3, zmm1, zmm1
        vfmadd231ps zmm3, zmm2, zmm2
        vcmpps  k1{k2}, zmm3, zmm19, 1
        vcmpps  k1{k1}, zmm3, zmm31, 14
        kortestw k1, k1
        jz      .nj
        vrsqrt14ps zmm4{k1}{z}, zmm3
        vaddps  zmm15{k1}, zmm15, zmm30
        vfmadd231ps zmm20{k1}, zmm0, zmm4
        vfmadd231ps zmm21{k1}, zmm1, zmm4
        vfmadd231ps zmm22{k1}, zmm2, zmm4
        vmovaps zmm5, zmm29
        vfmsub213ps zmm5, zmm4, zmm30           ; rsep/d - 1: wings
        vmaxk   zmm5, zmm5, 0.0
        vmink   zmm5, zmm5, 3.0
        vmulps  zmm6, zmm3, zmm4                ; d
        vfnmadd213ps zmm6, zmm14, zmm30         ; 1 - d/r: comfort
        vmulps  zmm6, zmm6, zmm6
        vfmadd231ps zmm5, zmm6, zmm13
        vmulps  zmm5, zmm5, zmm4
        vfnmadd231ps zmm23{k1}, zmm0, zmm5
        vfnmadd231ps zmm24{k1}, zmm1, zmm5
        vfnmadd231ps zmm25{k1}, zmm2, zmm5
        vaddps  zmm26{k1}, zmm26, [qBvx+rax*4]
        vaddps  zmm27{k1}, zmm27, [qBvy+rax*4]
        vaddps  zmm28{k1}, zmm28, [qBvz+rax*4]
.nj:    add     eax, 16
        cmp     eax, edx
        jb      .j
.rows:  dec     ecx
        jns     .row
        mov     eax, ebx
        sub     eax, ebp
%assign q 0
%rep 10
        %if q=0
        HSUM    [r14+rax*4], zmm15
        %else
        %assign qq 19+q
        HSUM    [r14+rax*4+q*(CH+16)*4], zmm%[qq]
        %endif
%assign q q+1
%endrep
        inc     ebx
        jmp     .bird
        ; ==================================================================== steer
.fly:   mov     ebx, ebp
.f16:   cmp     ebx, r12d
        jae     .done
        vmovups zmm16, [qBx+rbx*4]
        vmovups zmm17, [qBy+rbx*4]
        vmovups zmm18, [qBz+rbx*4]
        vmovups zmm19, [qBvx+rbx*4]
        vmovups zmm20, [qBvy+rbx*4]
        vmovups zmm21, [qBvz+rbx*4]
        ; ---- nearest point of the spine
        vmovk   zmm9, 1.0e30
        vpxord  zmm10, zmm10, zmm10
        xor     ecx, ecx
.sp:    vsubps  zmm0, zmm16, [r15+L_NX0*4+rcx*4]{1to16}
        vsubps  zmm1, zmm17, [r15+L_NY0*4+rcx*4]{1to16}
        vsubps  zmm2, zmm18, [r15+L_NZ0*4+rcx*4]{1to16}
        vbroadcastss zmm3, [r15+(L_NX0+1)*4+rcx*4]
        vbroadcastss zmm4, [r15+(L_NY0+1)*4+rcx*4]
        vbroadcastss zmm5, [r15+(L_NZ0+1)*4+rcx*4]
        vsubps  zmm3, zmm3, [r15+L_NX0*4+rcx*4]{1to16}
        vsubps  zmm4, zmm4, [r15+L_NY0*4+rcx*4]{1to16}
        vsubps  zmm5, zmm5, [r15+L_NZ0*4+rcx*4]{1to16}
        vmulps  zmm6, zmm0, zmm3
        vfmadd231ps zmm6, zmm1, zmm4
        vfmadd231ps zmm6, zmm2, zmm5
        vmulps  zmm6, zmm6, [tkn+rcx*4]{1to16}
        vsat    zmm6
        vfnmadd231ps zmm0, zmm6, zmm3
        vfnmadd231ps zmm1, zmm6, zmm4
        vfnmadd231ps zmm2, zmm6, zmm5
        vmulps  zmm0, zmm0, zmm0
        vfmadd231ps zmm0, zmm1, zmm1
        vfmadd231ps zmm0, zmm2, zmm2
        vcmpps  k1, zmm0, zmm9, 1
        vmovaps zmm9{k1}, zmm0
        vcvtsi2ss xmm7, xmm7, ecx
        vbroadcastss zmm7, xmm7
        vaddps  zmm10{k1}, zmm6, zmm7
        inc     ecx
        cmp     ecx, 7
        jb      .sp
        vmink   zmm10, zmm10, 6.9999
        vrndscaleps zmm11, zmm10, 9
        vsubps  zmm10, zmm10, zmm11             ; fraction
        vcvtps2dq zmm11, zmm11
        vpaddk  zmm12, zmm11, 1
%macro NODE 2                                   ; zmm = spine quantity at this bird (zmm8 tmp)
        vmovups ymm8, [r15+%2*4]
        vpermps %1, zmm11, zmm8
        vpermps zmm8, zmm12, zmm8
        vsubps  zmm8, zmm8, %1
        vfmadd231ps %1, zmm8, zmm10
%endmacro
        ; ---- along with the desk: the spine's own velocity
        VB      zmm7, L_kgui
        NODE    zmm0, L_UX0
        NODE    zmm1, L_UY0
        NODE    zmm2, L_UZ0
        vsubps  zmm0, zmm0, zmm19
        vsubps  zmm1, zmm1, zmm20
        vsubps  zmm2, zmm2, zmm21
        vmulps  zmm22, zmm0, zmm7               ; acceleration
        vmulps  zmm23, zmm1, zmm7
        vmulps  zmm24, zmm2, zmm7
        ; ---- how far out this bird dares to fly: its own temper, times a torn slow field
        vmulk   zmm0, zmm16, 0.052
        vmulk   zmm1, zmm17, 0.075
        vmulk   zmm2, zmm18, 0.052
        vbroadcastss zmm3, [timev]
        vmulk   zmm3, zmm3, 0.13
        vaddps  zmm0, zmm0, zmm3
        vaddk   zmm2, zmm2, 77.7
        vsubps  zmm2, zmm2, zmm3
        sub     rsp, 192                        ; n3 uses zmm0-15: keep the spine lookup
        vmovups [rsp], zmm10
        vmovdqu32 [rsp+64], zmm11
        vmovdqu32 [rsp+128], zmm12
        call    n3
        vmovups zmm10, [rsp]
        vmovdqu32 zmm11, [rsp+64]
        vmovdqu32 zmm12, [rsp+128]
        add     rsp, 192
        vmulps  zmm0, zmm0, [r15+L_torn*4]{1to16}
        vaddk   zmm0, zmm0, 0.42
        vmovups zmm1, [qBid+rbx*4]
        vma231k zmm0, zmm1, 0.82
        vmaxk   zmm26, zmm0, 0.12
        ; ---- keep inside the ribbon
        NODE    zmm0, L_NX0
        NODE    zmm1, L_NY0
        NODE    zmm2, L_NZ0
        vsubps  zmm0, zmm16, zmm0
        vsubps  zmm1, zmm17, zmm1
        vsubps  zmm2, zmm18, zmm2
        NODE    zmm3, L_BX0
        NODE    zmm4, L_BY0
        NODE    zmm5, L_BZ0
        vmulps  zmm6, zmm0, zmm3
        vfmadd231ps zmm6, zmm1, zmm4
        vfmadd231ps zmm6, zmm2, zmm5            ; along the normal
        vfnmadd231ps zmm0, zmm6, zmm3
        vfnmadd231ps zmm1, zmm6, zmm4
        vfnmadd231ps zmm2, zmm6, zmm5           ; the rest
        NODE    zmm7, L_RN0
        vmulps  zmm7, zmm7, zmm26
        vabs    zmm9, zmm6
        vsubps  zmm9, zmm9, zmm7
        vmaxk   zmm9, zmm9, 0.0
        vmink   zmm9, zmm9, 12.0
        VB      zmm13, L_kin
        vmulps  zmm9, zmm9, zmm13
        vpandk  zmm6, zmm6, 0x80000000
        vpxord  zmm9, zmm9, zmm6
        vfnmadd231ps zmm22, zmm9, zmm3
        vfnmadd231ps zmm23, zmm9, zmm4
        vfnmadd231ps zmm24, zmm9, zmm5
        vmulps  zmm3, zmm0, zmm0
        vfmadd231ps zmm3, zmm1, zmm1
        vfmadd231ps zmm3, zmm2, zmm2
        vmaxk   zmm3, zmm3, 1.0e-4
        vrsqrt14ps zmm4, zmm3
        vmulps  zmm3, zmm3, zmm4                ; distance across
        NODE    zmm7, L_RT0
        vmulps  zmm7, zmm7, zmm26
        vsubps  zmm3, zmm3, zmm7
        vmaxk   zmm3, zmm3, 0.0
        vmink   zmm3, zmm3, 12.0
        vmulps  zmm3, zmm3, zmm13
        vmulps  zmm3, zmm3, zmm4
        vfnmadd231ps zmm22, zmm3, zmm0
        vfnmadd231ps zmm23, zmm3, zmm1
        vfnmadd231ps zmm24, zmm3, zmm2
        ; ---- home: where the others are
        VB      zmm0, L_CX
        VB      zmm1, L_CY
        VB      zmm2, L_CZ
        vsubps  zmm0, zmm0, zmm16
        vsubps  zmm1, zmm1, zmm17
        vsubps  zmm2, zmm2, zmm18
        vmulps  zmm3, zmm0, zmm0
        vfmadd231ps zmm3, zmm1, zmm1
        vfmadd231ps zmm3, zmm2, zmm2
        vaddk   zmm3, zmm3, 1200.0
        vrsqrt14ps zmm3, zmm3
        vmulps  zmm3, zmm3, [r15+L_khom*4]{1to16}
        vfmadd231ps zmm22, zmm3, zmm0
        vfmadd231ps zmm23, zmm3, zmm1
        vfmadd231ps zmm24, zmm3, zmm2
        ; ---- the seven
        mov     eax, ebx
        sub     eax, ebp
%define SUMQ(k) [r14+rax*4+(k)*(CH+16)*4]
        vmovups zmm13, SUMQ(0)
        vmaxk   zmm0, zmm13, 1.0
        vrcp14ps zmm14, zmm0
        VB      zmm7, L_ksep
        vfmadd231ps zmm22, zmm7, SUMQ(4)
        vfmadd231ps zmm23, zmm7, SUMQ(5)
        vfmadd231ps zmm24, zmm7, SUMQ(6)
        VB      zmm7, L_kcen
        vmulps  zmm7, zmm7, zmm14
        vfmadd231ps zmm22, zmm7, SUMQ(1)
        vfmadd231ps zmm23, zmm7, SUMQ(2)
        vfmadd231ps zmm24, zmm7, SUMQ(3)
        VB      zmm7, L_kali
        vcmpk   k1, zmm13, gt, 0.5
        vmovaps zmm7{k1}{z}, zmm7
        vmulps  zmm0, zmm14, SUMQ(7)
        vsubps  zmm0, zmm0, zmm19
        vfmadd231ps zmm22, zmm7, zmm0
        vmulps  zmm0, zmm14, SUMQ(8)
        vsubps  zmm0, zmm0, zmm20
        vfmadd231ps zmm23, zmm7, zmm0
        vmulps  zmm0, zmm14, SUMQ(9)
        vsubps  zmm0, zmm0, zmm21
        vfmadd231ps zmm24, zmm7, zmm0
        ; ---- pressure: nobody likes a crush. down the gradient of the crowd's density
        vaddk   zmm0, zmm16, 126.0
        vmulk   zmm0, zmm0, 0.25
        vaddk   zmm1, zmm17, -2.0
        vmulk   zmm1, zmm1, 0.25
        vaddk   zmm2, zmm18, -204.0
        vmulk   zmm2, zmm2, 0.25
        vrndscaleps zmm3, zmm0, 9
        vsubps  zmm0, zmm0, zmm3
        vcvtps2dq zmm3, zmm3
        vrndscaleps zmm4, zmm1, 9
        vsubps  zmm1, zmm1, zmm4
        vcvtps2dq zmm4, zmm4
        vrndscaleps zmm5, zmm2, 9
        vsubps  zmm2, zmm2, zmm5
        vcvtps2dq zmm5, zmm5
%macro RHO 4                                    ; out, dx dy dz
        vpaddk  zmm6, zmm3, %2
        vpandk  zmm6, zmm6, 63
        vpaddk  zmm7, zmm4, %3
        vpandk  zmm7, zmm7, 31
        vpslld  zmm7, zmm7, 12
        vpord   zmm6, zmm6, zmm7
        vpaddk  zmm7, zmm5, %4
        vpandk  zmm7, zmm7, 63
        vpslld  zmm7, zmm7, 6
        vpord   zmm6, zmm6, zmm7
        kxnorw  k1, k1, k1
        vgatherdps %1{k1}, [rho+zmm6*4]
%endmacro
        RHO     zmm25, 0,0,0
        RHO     zmm26, 1,0,0
        RHO     zmm27, 0,1,0
        RHO     zmm28, 1,1,0
        RHO     zmm8, 0,0,1
        RHO     zmm9, 1,0,1
        RHO     zmm13, 0,1,1
        RHO     zmm15, 1,1,1
        vsubps  zmm26, zmm26, zmm25             ; x differences, x values
        vfmadd231ps zmm25, zmm26, zmm0
        vsubps  zmm28, zmm28, zmm27
        vfmadd231ps zmm27, zmm28, zmm0
        vsubps  zmm9, zmm9, zmm8
        vfmadd231ps zmm8, zmm9, zmm0
        vsubps  zmm15, zmm15, zmm13
        vfmadd231ps zmm13, zmm15, zmm0
        vmix    zmm26, zmm28, zmm1
        vmix    zmm9, zmm15, zmm1
        vmix    zmm26, zmm9, zmm2               ; d/dx
        vsubps  zmm27, zmm27, zmm25             ; y
        vfmadd231ps zmm25, zmm27, zmm1
        vsubps  zmm13, zmm13, zmm8
        vfmadd231ps zmm8, zmm13, zmm1
        vmix    zmm27, zmm13, zmm2              ; d/dy
        vsubps  zmm8, zmm8, zmm25               ; d/dz
        vfmadd231ps zmm25, zmm8, zmm2           ; density
        VB      zmm0, L_rho0
        vaddps  zmm1, zmm25, zmm0
        vmulk   zmm2, zmm0, 0.4
        vsubps  zmm2, zmm25, zmm2
        vdivps  zmm2, zmm2, zmm0
        vsat    zmm2
        VB      zmm3, L_kprs
        vmulps  zmm2, zmm2, zmm3
        vdivps  zmm2, zmm2, zmm1
        vmulk   zmm3, zmm25, 0.6                ; steeper when really crowded
        vmaxk   zmm3, zmm3, 1.0
        vmulps  zmm2, zmm2, zmm3
        vfnmadd231ps zmm22, zmm2, zmm26
        vfnmadd231ps zmm23, zmm2, zmm27
        vfnmadd231ps zmm24, zmm2, zmm8
        ; ---- look further when alone, nearer in a crowd
        vmovk   zmm0, 7.0
        vsubps  zmm0, zmm0, zmm13
        vmulk   zmm0, zmm0, 0.03
        vmink   zmm0, zmm0, 0.12
        vmaxk   zmm0, zmm0, -0.12
        vaddk   zmm0, zmm0, 1.0
        vmulps  zmm0, zmm0, [qBr+rbx*4]
        vmaxk   zmm0, zmm0, 0.5
        vmink   zmm0, zmm0, 2.0
        vmovups [qAr+rbx*4], zmm0
        ; ---- wind: slow gusts, 25 m across, that fold the sheet
        VB      zmm28, L_knoi
        vbroadcastss zmm27, [timev]
        vmulk   zmm27, zmm27, 0.22
%assign q 0
%rep 3
        vmulk   zmm0, zmm16, 0.041
        vmulk   zmm1, zmm17, 0.055
        vmulk   zmm2, zmm18, 0.041
        %if q=1
        vaddk   zmm0, zmm0, 31.7
        %elif q=2
        vaddk   zmm1, zmm1, 57.3
        %endif
        vaddps  zmm1, zmm1, zmm27
        vsubps  zmm2, zmm2, zmm27
        call    n3
        %assign qq 22+q
        vfmadd231ps zmm%[qq], zmm0, zmm28
%assign q q+1
%endrep
        ; ---- and nobody flies quite straight
        VB      zmm28, L_jit
        mov     eax, [frame]
        imul    eax, eax, 0x3c6ef372
        vpbroadcastd zmm0, eax
        vpaddd  zmm0, zmm0, [qBid+rbx*4]
%assign q 0
%rep 3
        call    vhash
        vmovaps zmm8, zmm0
        call    vu2f
        vsubk   zmm0, zmm0, 0.5
        %assign qq 22+q
        vfmadd231ps zmm%[qq], zmm0, zmm28
        vmovaps zmm0, zmm8
%assign q q+1
%endrep
        ; ---- the falcon
        vmovss  xmm0, [r15+L_fear*4]
        vucomiss xmm0, [k_eps]
        jbe     .nofear
        vbroadcastss zmm8, xmm0
        VB      zmm0, L_FX
        VB      zmm1, L_FY
        VB      zmm2, L_FZ
        vsubps  zmm0, zmm16, zmm0
        vsubps  zmm1, zmm17, zmm1
        vsubps  zmm2, zmm18, zmm2
        vmulps  zmm3, zmm0, zmm0
        vfmadd231ps zmm3, zmm1, zmm1
        vfmadd231ps zmm3, zmm2, zmm2
        vmaxk   zmm3, zmm3, 0.01
        vrsqrt14ps zmm4, zmm3
        vmulps  zmm3, zmm3, zmm4
        vmulk   zmm3, zmm3, 0.030
        vmovk   zmm5, 1.0
        vsubps  zmm3, zmm5, zmm3
        vmaxk   zmm3, zmm3, 0.0
        vmulps  zmm3, zmm3, zmm8
        vmulk   zmm3, zmm3, 120.0
        vmulps  zmm3, zmm3, zmm4
        vfmadd231ps zmm22, zmm3, zmm0
        vfmadd231ps zmm23, zmm3, zmm1
        vfmadd231ps zmm24, zmm3, zmm2
.nofear:
        ; ---- never into the water, until it is time
        VB      zmm7, L_land
        vmovk   zmm0, 7.0
        vsubps  zmm0, zmm0, zmm17
        vmaxk   zmm0, zmm0, 0.0
        vmulk   zmm0, zmm0, 3.0
        vmovk   zmm1, 1.0
        vsubps  zmm1, zmm1, zmm7
        vfmadd231ps zmm23, zmm0, zmm1
        ; ---- muscles: about 2.5 g
        vmulps  zmm0, zmm22, zmm22
        vfmadd231ps zmm0, zmm23, zmm23
        vfmadd231ps zmm0, zmm24, zmm24
        vmaxk   zmm0, zmm0, 0.01
        vrsqrt14ps zmm1, zmm0
        VB      zmm2, L_amax
        vmulps  zmm1, zmm1, zmm2
        vmink   zmm1, zmm1, 1.0
        vmulps  zmm22, zmm22, zmm1
        vmulps  zmm23, zmm23, zmm1
        vmulps  zmm24, zmm24, zmm1
        ; ---- to turn, a bird must roll: the wings' normal follows the lift it needs
        vmovaps zmm0, zmm22
        vaddk   zmm1, zmm23, 9.8
        vmovaps zmm2, zmm24
        vmulps  zmm3, zmm19, zmm19
        vfmadd231ps zmm3, zmm20, zmm20
        vfmadd231ps zmm3, zmm21, zmm21
        vmaxk   zmm3, zmm3, 0.01
        vmulps  zmm4, zmm0, zmm19
        vfmadd231ps zmm4, zmm1, zmm20
        vfmadd231ps zmm4, zmm2, zmm21
        vdivps  zmm4, zmm4, zmm3
        vfnmadd231ps zmm0, zmm4, zmm19
        vfnmadd231ps zmm1, zmm4, zmm20
        vfnmadd231ps zmm2, zmm4, zmm21
        call    vnorm3
        vmovk   zmm3, 0.34
        vmovups zmm4, [qBnx+rbx*4]
        vmovups zmm5, [qBny+rbx*4]
        vmovups zmm6, [qBnz+rbx*4]
        vsubps  zmm0, zmm0, zmm4
        vsubps  zmm1, zmm1, zmm5
        vsubps  zmm2, zmm2, zmm6
        vfmadd213ps zmm0, zmm3, zmm4
        vfmadd213ps zmm1, zmm3, zmm5
        vfmadd213ps zmm2, zmm3, zmm6
        call    vnorm3
        vmovups [qAnx+rbx*4], zmm0
        vmovups [qAny+rbx*4], zmm1
        vmovups [qAnz+rbx*4], zmm2
        ; ---- fly
        vma231k zmm19, zmm22, DT
        vma231k zmm20, zmm23, DT
        vma231k zmm21, zmm24, DT
        vmulps  zmm0, zmm19, zmm19
        vfmadd231ps zmm0, zmm20, zmm20
        vfmadd231ps zmm0, zmm21, zmm21
        vmaxk   zmm0, zmm0, 0.01
        vrsqrt14ps zmm0, zmm0
        vmovups zmm1, [qBid+rbx*4]               ; each bird has its own idea of the right speed
        vmulk   zmm1, zmm1, 0.12
        vaddk   zmm1, zmm1, 0.94
        vmulps  zmm1, zmm1, [r15+L_v0*4]{1to16}
        vmulps  zmm0, zmm0, zmm1
        vsubk   zmm0, zmm0, 1.0
        vmulk   zmm0, zmm0, 0.14
        vaddk   zmm0, zmm0, 1.0
        vmulps  zmm19, zmm19, zmm0
        vmulps  zmm20, zmm20, zmm0
        vmulps  zmm21, zmm21, zmm0
        vmovups [qAvx+rbx*4], zmm19
        vmovups [qAvy+rbx*4], zmm20
        vmovups [qAvz+rbx*4], zmm21
        vma231k zmm16, zmm19, DT
        vma231k zmm17, zmm20, DT
        vma231k zmm18, zmm21, DT
        vcmpk   k1, zmm7, gt, 0.5               ; down among the reeds: gone
        vcmpk   k2, zmm17, lt, 1.8
        kandw   k1, k1, k2
        vmovk   zmm0, -1000.0
        vmovaps zmm17{k1}, zmm0
        vmovups [qAx+rbx*4], zmm16
        vmovups [qAy+rbx*4], zmm17
        vmovups [qAz+rbx*4], zmm18
        vmovups zmm0, [qBid+rbx*4]
        vmovups [qAid+rbx*4], zmm0
        vmulk   zmm0, zmm0, 0.07
        vaddk   zmm0, zmm0, 0.29                ; 9 to 11 beats a second
        vaddps  zmm0, zmm0, [qBph+rbx*4]
        vfract  zmm1, zmm0, zmm2
        vmovups [qAph+rbx*4], zmm1
        add     ebx, 16
        jmp     .f16
.done:  add     rsp, 64+9*8+56
        ret
        section .rodata
        align 4
k_1p5:  dd 1.5
k_i64:  dd 0.015625
k_q25:  dd 0.25
k_p35:  dd 0.35
k_1p0:  dd 1.0
k_eps:  dd 1.0e-4
        section .text

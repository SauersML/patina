; lib/test.asm - a picture that exercises the runtime: noise, math, bloom, film stock.
        %include "lib/rt.inc"
film_init: ret
film_step: ret
film_draw:
        PFOR    row, H
        ret
row:    mov     r12, rdi
        imul    rbx, rdi, W*4
        vcvtsi2ss xmm0, xmm0, edi
        vsubss  xmm0, xmm0, [rt_h2]
        vdivss  xmm0, xmm0, [rt_h2]
        vbroadcastss zmm20, xmm0                ; y -1..1
        xor     ebp, ebp
.x:     vpbroadcastd zmm0, ebp
        vpaddd  zmm0, zmm0, [rt_iotai]
        vcvtdq2ps zmm0, zmm0
        vsubps  zmm0, zmm0, [rt_w2]{1to16}
        vdivps  zmm21, zmm0, [rt_h2]{1to16}     ; x, square units
        vmulk   zmm0, zmm21, 2.0
        vmulk   zmm1, zmm20, 2.0
        vbroadcastss zmm2, [timev]
        mov     eax, 5
        call    f3
        vmovaps zmm22, zmm0
        ; angle + radius -> rings bent by the noise
        vmovaps zmm0, zmm20
        vmovaps zmm1, zmm21
        call    vatan2
        vmovaps zmm23, zmm0
        vmulps  zmm0, zmm20, zmm20
        vfmadd231ps zmm0, zmm21, zmm21
        vsqrtps zmm24, zmm0
        vmulk   zmm0, zmm24, 24.0
        vfmadd231ps zmm0, zmm22, [k9]{1to16}
        vaddps  zmm0, zmm0, zmm23
        call    vsincos
        vmulps  zmm0, zmm0, zmm0
        vmulps  zmm0, zmm0, zmm0
        vmulps  zmm0, zmm0, zmm0                ; sin^8
        vmulk   zmm2, zmm24, -1.5
        vmovaps zmm25, zmm0
        vmovaps zmm0, zmm2
        call    vexp
        vmulps  zmm25, zmm25, zmm0
        lea     rax, [fbR]
        add     rax, rbx
        vmulk   zmm0, zmm25, 6.0
        vmovups [rax+rbp*4], zmm0
        vmulk   zmm0, zmm25, 2.2
        vmovups [rax+rbp*4+PIX*4], zmm0
        vmulk   zmm0, zmm25, 0.7
        vma231k zmm0, zmm24, 0.02
        vmovups [rax+rbp*4+PIX*8], zmm0
        add     ebp, 16
        cmp     ebp, W
        jb      .x
        ret
        section .rodata
k9:     dd 9.0

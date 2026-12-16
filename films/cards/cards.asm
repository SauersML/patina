; cards.asm - the title and the credits: words as light on black, through the same lens and film stock as everything else.
        %include "lib/rt.inc"
film_init:
        mov     dword [rt_vig], 0
        ret
film_step: ret
film_draw:
        PFOR    row, H
        ret
row:    imul    rdi, rdi, W*4
        lea     rax, [fbR]
        add     rax, rdi
        vpxord  zmm0, zmm0, zmm0
        mov     ecx, W*4
.l:     sub     ecx, 64
        vmovaps [rax+rcx], zmm0
        vmovaps [rax+rcx+PIX*4], zmm0
        vmovaps [rax+rcx+PIX*8], zmm0
        jnz     .l
        ret

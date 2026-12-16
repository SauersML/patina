; bird.asm - film V. A hundred thousand starlings, each watching about seven others, over flooded fields at dusk.
        %include "lib/rt.inc"
        %include "bird/build/lanes.inc"
        %include "bird/sim.inc"
        %include "bird/flock.inc"
        %include "bird/sky.inc"
        %include "bird/comp.inc"
        section .text
film_init:
        mov     dword [rt_sat], __?float32?__(1.30)
        mov     dword [rt_contrast], __?float32?__(1.26)
        mov     dword [rt_bloom], __?float32?__(0.05)
        call    flock_init
        call    land_init
%ifdef DEV
        %include "bird/dev.inc"
%endif
        ret
film_step:
        call    sim_step
%ifdef DEV
        cmp     dword [rt_first], 999999        ; a simulation run draws nothing: tell the camera operator where the birds are
        jne     .nc
        sub     rsp, 24
        mov     ecx, [nb]
        mov     [rsp+12], ecx
%assign q 0
%rep 3
        vxorps  xmm0, xmm0, xmm0
        xor     eax, eax
.cs%[q]: cmp    eax, ecx
        jae     .ce%[q]
        vaddss  xmm0, xmm0, [qAx+q*ASTR+rax*4]
        inc     eax
        jmp     .cs%[q]
.ce%[q]:
        vcvtsi2ss xmm1, xmm1, ecx
        vdivss  xmm0, xmm0, xmm1
        vmovss  [rsp+q*4], xmm0
%assign q q+1
%endrep
        mov     edi, 1
        mov     rsi, rsp
        mov     edx, 16
        mov     eax, 1
        syscall
        add     rsp, 24
.nc:
        mov     eax, [frame]                    ; save the state after the last step
        inc     eax
        cmp     eax, [rt_last]
        jne     .ns
        mov     rdi, [dev_out]
        test    rdi, rdi
        jz      .ns
        mov     eax, [frame]
        inc     eax
        mov     [dev_fr], eax
        mov     esi, 0x241
        mov     edx, 0x1b6
        mov     eax, 2
        syscall
        mov     ebx, eax
        mov     edi, ebx
        lea     rsi, [qAx]
        mov     edx, (N+32)*8*NARR
        mov     eax, 1
        syscall
        mov     edi, ebx
        lea     rsi, [nb]
        mov     edx, 8
        mov     eax, 1
        syscall
        mov     edi, ebx
        lea     rsi, [dev_fr]
        mov     edx, 4
        mov     eax, 1
        syscall
        mov     edi, ebx
        mov     eax, 3
        syscall
.ns:
%endif
        ret
film_draw:
        call    flock_draw
        call    picture
        ret
%ifdef DEV
        section .bss
        alignb 8
dev_out: resq 1
dev_fr: resd 1
%endif

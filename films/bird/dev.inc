; dev.inc - (only with -DDEV) argv[6] = threads, argv[7] = state file to start from, argv[8] = where to save the last state.
        cmp     qword [r15], 7
        jb      .nosnap
        mov     rdi, [r15+56]
        cmp     byte [rdi], '-'
        je      .nosnap
        call    rt_load
        mov     rsi, rax
        lea     rdi, [qAx]
        mov     ecx, (N+32)*2*NARR
        rep movsd
        lea     rdi, [nb]
        movsd
        movsd
        lodsd
        mov     [frame], eax
.nosnap:
        cmp     qword [r15], 8
        jb      .noout
        mov     rdi, [r15+64]
        mov     [dev_out], rdi
.noout:

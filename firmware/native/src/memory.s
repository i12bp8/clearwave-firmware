/* SPDX-License-Identifier: Apache-2.0
 * Size-oriented ARM EABI memory helpers for the Cortex-M0+.
 * Leaf routines, only r0-r3 clobbered. Avoid unaligned word accesses.
 * The 4 suffix guarantees alignment of pointers, not the byte count.
 */
.syntax unified
.thumb
.section .text.cw_memory,"ax",%progbits
.p2align 1

/* r0 destination, r1 source, r2 bytes. Copy backwards for an overlap
 * with the destination above the source. */
.global __aeabi_memmove, __aeabi_memmove4
.thumb_func
__aeabi_memmove:
    cmp r0, r1
    bls __aeabi_memcpy
    subs r3, r0, r1
    cmp r3, r2
    bhs __aeabi_memcpy
1:
    subs r2, #1
    ldrb r3, [r1, r2]
    strb r3, [r0, r2]
    bne 1b
    bx lr
.thumb_set __aeabi_memmove4, __aeabi_memmove

.global __aeabi_memcpy, __aeabi_memcpy4
.thumb_func
__aeabi_memcpy:
    movs r3, r0
    orrs r3, r1
    lsls r3, #30
    bne 3f
.thumb_func
__aeabi_memcpy4:
    /* Four words per branch without saving registers on the stack.
     * Carry means a full block remains. Restore the final 0..15 bytes. */
    subs r2, #16
    blo .Ltail2
.Lblock2:
    .rept 4
    ldmia r1!, {r3}
    stmia r0!, {r3}
    .endr
    subs r2, #16
    bhs .Lblock2
.Ltail2:
    adds r2, #16
2:
    cmp r2, #4
    blo 3f
    ldmia r1!, {r3}
    stmia r0!, {r3}
    subs r2, #4
    b 2b
3:
    cmp r2, #0
    beq 5f
4:
    ldrb r3, [r1]
    strb r3, [r0]
    adds r1, #1
    adds r0, #1
    subs r2, #1
    bne 4b
5:
    bx lr

/* ARM EABI order: r0 destination, r1 bytes, r2 fill. */
.global __aeabi_memclr, __aeabi_memclr4, __aeabi_memset, __aeabi_memset4
.thumb_func
__aeabi_memclr:
    movs r2, #0
    b 6f
.thumb_set __aeabi_memclr4, __aeabi_memclr
.thumb_func
__aeabi_memset:
    uxtb r2, r2
    lsls r3, r2, #8
    orrs r2, r3
    lsls r3, r2, #16
    orrs r2, r3
6:
    lsls r3, r0, #30
    bne 8f
    /* Four words per branch without saving registers on the stack.
     * Carry means a full block remains. Restore the final 0..15 bytes. */
    subs r1, #16
    blo .Ltail7
.Lblock7:
    .rept 4
    stmia r0!, {r2}
    .endr
    subs r1, #16
    bhs .Lblock7
.Ltail7:
    adds r1, #16
7:
    cmp r1, #4
    blo 8f
    stmia r0!, {r2}
    subs r1, #4
    b 7b
8:
    cmp r1, #0
    beq 10f
9:
    subs r1, #1
    strb r2, [r0, r1]
    bne 9b
10:
    bx lr
.thumb_set __aeabi_memset4, __aeabi_memset

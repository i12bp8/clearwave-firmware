#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Exercise the actual linked Thumb EABI helpers, including overlap and tails."""
from pathlib import Path
import argparse
from elftools.elf.elffile import ELFFile
from unicorn import UC_HOOK_CODE, Uc, UC_ARCH_ARM, UC_MODE_THUMB, UC_MODE_MCLASS
from unicorn.arm_const import (UC_CPU_ARM_CORTEX_M0, UC_ARM_REG_R0, UC_ARM_REG_R1,
                               UC_ARM_REG_R2, UC_ARM_REG_R4, UC_ARM_REG_R11,
                               UC_ARM_REG_PC, UC_ARM_REG_LR, UC_ARM_REG_SP)


def check(image, elf, fusion=False, baseline=False):
    stop, ram = 0x08000000, 0x20000000
    cpu = Uc(UC_ARCH_ARM, UC_MODE_THUMB | UC_MODE_MCLASS)
    cpu.ctl_set_cpu_model(UC_CPU_ARM_CORTEX_M0)
    cpu.mem_map(stop, 0x20000)
    cpu.mem_write(stop + 0x2800, image)
    cpu.mem_map(ram, 0x4000)
    seed = bytes((i * 197 + i // 257) % 256 for i in range(3072))
    symbols = elf.get_section_by_name(".symtab")
    saved = {i: 0x5500 + i for i in range(UC_ARM_REG_R4, UC_ARM_REG_R11 + 1)}
    saved[UC_ARM_REG_SP] = ram + 0x4000
    for reg, value in saved.items():
        cpu.reg_write(reg, value)
    cases = 0
    sizes = (4, 16, 128, 1024)
    instructions = {}

    def count_instruction(cpu, address, size, key):
        instructions[key] += 1

    for op in ("memcpy", "memmove", "memclr", "memset"):
        for suffix in ([""] if fusion else ["", "4"]):
            # The pinned Fusion build uses C library calls with the fill
            # argument second. Compare zero fill with EABI memclr.
            name = ("memset" if op == "memclr" else op) if fusion else "__aeabi_" + op + suffix
            addr = symbols.get_symbol_by_name(name)[0]["st_value"]
            align = 4 if suffix else 1
            for n in [*range(18), 31, 32, 33, 63, 64, 65, 127, 128, 255, 256, 511, 1024]:
                for dst in range(1504, 1508, align):
                    sources = list(range(64, 68, align))
                    if op == "memmove":
                        sources.extend(range(dst - 8, dst + 9, align))
                    for src in sources if op in ("memcpy", "memmove") else [None]:
                        expected = bytearray(seed)
                        if src is None:
                            b, c = n, 0x1234AB
                            expected[dst:dst+n] = bytes([0 if op == "memclr" else c & 255]) * n
                        else:
                            b, c = ram + src, n
                            expected[dst:dst+n] = seed[src:src+n]
                        if fusion and src is None:
                            b, c = (0 if op == "memclr" else c), n
                        cpu.mem_write(ram, seed)
                        cpu.reg_write(UC_ARM_REG_R0, ram + dst)
                        cpu.reg_write(UC_ARM_REG_R1, b)
                        cpu.reg_write(UC_ARM_REG_R2, c)
                        cpu.reg_write(UC_ARM_REG_LR, stop | 1)
                        # Sample aligned calls from one word to a full frame. Hook only
                        # these calls so the overlap matrix stays inexpensive.
                        sample = (fusion or suffix) and dst == 1504 and src in (None, 64) and n in sizes
                        if sample:
                            instructions[op, n] = 0
                            cpu.ctl_flush_tb()
                            hook = cpu.hook_add(UC_HOOK_CODE, count_instruction, (op, n))
                        cpu.emu_start(addr | 1, stop, count=20000)
                        if sample:
                            cpu.hook_del(hook)
                        if (cpu.reg_read(UC_ARM_REG_PC) != stop or cpu.mem_read(ram, len(seed)) != expected
                                or any(cpu.reg_read(k) != v for k, v in saved.items())):
                            raise ValueError((name, src, dst, n))
                        cases += 1
    if len(instructions) != 4 * len(sizes) or not all(instructions.values()):
        raise ValueError("Missing instruction counts")
    print("Aligned Thumb instructions by byte count", sizes)
    for op in ("memcpy", "memmove", "memclr", "memset"):
        print(op, *(instructions[op, n] for n in sizes))
    if not fusion and not baseline:
        for op, limit in (("memcpy", 660), ("memmove", 670), ("memclr", 410), ("memset", 410)):
            if instructions[op, 1024] > limit:
                raise ValueError(f"{op} exceeded {limit} instructions for 1024 aligned bytes")
    print(f"ARM memory helpers passed {cases} cases.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("elf", type=Path)
    parser.add_argument("--fusion", action="store_true", help="Use Fusion 7 C library calling conventions")
    parser.add_argument("--baseline", action="store_true", help="Report counts without ClearWave performance limits")
    args = parser.parse_args()
    with args.elf.open("rb") as source:
        check(args.image.read_bytes(), ELFFile(source), args.fusion, args.baseline)

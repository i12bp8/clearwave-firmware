#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Exercise the actual linked Thumb EABI helpers, including overlap and tails."""
from pathlib import Path
import sys
from elftools.elf.elffile import ELFFile
from unicorn import Uc, UC_ARCH_ARM, UC_MODE_THUMB, UC_MODE_MCLASS
from unicorn.arm_const import (UC_CPU_ARM_CORTEX_M0, UC_ARM_REG_R0, UC_ARM_REG_R1,
                               UC_ARM_REG_R2, UC_ARM_REG_R4, UC_ARM_REG_R11,
                               UC_ARM_REG_PC, UC_ARM_REG_LR, UC_ARM_REG_SP)


def check(image, elf):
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
    for op in ("memcpy", "memmove", "memclr", "memset"):
        for suffix in ("", "4"):
            name = "__aeabi_" + op + suffix
            addr = symbols.get_symbol_by_name(name)[0]["st_value"]
            align = 4 if suffix else 1
            for n in [*range(16), 31, 64, 127, 128, 255, 256, 511, 1024]:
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
                        cpu.mem_write(ram, seed)
                        cpu.reg_write(UC_ARM_REG_R0, ram + dst)
                        cpu.reg_write(UC_ARM_REG_R1, b)
                        cpu.reg_write(UC_ARM_REG_R2, c)
                        cpu.reg_write(UC_ARM_REG_LR, stop | 1)
                        cpu.emu_start(addr | 1, stop, count=20000)
                        if (cpu.reg_read(UC_ARM_REG_PC) != stop or cpu.mem_read(ram, len(seed)) != expected
                                or any(cpu.reg_read(k) != v for k, v in saved.items())):
                            raise ValueError((name, src, dst, n))
                        cases += 1
    print(f"ARM memory helpers passed {cases} cases.")


if __name__ == "__main__":
    with open(sys.argv[2], "rb") as source:
        check(Path(sys.argv[1]).read_bytes(), ELFFile(source))

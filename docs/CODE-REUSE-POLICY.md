# Alphex Source Reuse and Licensing Policy

## Purpose

Alphex can learn from and reuse appropriate open-source components without pretending that every component is portable or license-free. The product kernel remains an independently designed and implemented kernel.

## Linux source

The Linux kernel is licensed GPL-2.0-only as a whole, with an explicit syscall exception. Individual files must be checked for their own SPDX identifier and dependencies. Any Linux-origin source copied or adapted must have its origin, copyright notices, license, modifications and distribution obligations recorded.

Official references:
- Linux kernel licensing rules: https://docs.kernel.org/process/license-rules.html
- Linux kernel ABI documentation: https://docs.kernel.org/admin-guide/abi.html
- Linux driver interface stability explanation: https://docs.kernel.org/process/stable-api-nonsense.html

## Import checklist

No file is imported until the maintainer records:

- Component name and original repository.
- Exact upstream commit or release.
- Source file paths and SPDX identifiers.
- Copyright and attribution notices.
- Dependency/license compatibility review.
- Modifications made for Alphex.
- Build and test instructions.
- Security owner and update strategy.

## Reuse categories

1. **Portable libraries and algorithms:** preferred where license and dependencies permit.
2. **User-space utilities and libraries:** may be ported where their system-call and libc assumptions can be met.
3. **Kernel algorithms:** may be adapted after license review and interface redesign.
4. **Linux drivers:** not directly portable; require ADI ports or compatibility adapters.
5. **Linux user-space ABI definitions:** may inform the Linux compatibility implementation. ABI compatibility is not the same as linking Linux kernel internals.

## No false attribution

Alphex must not claim it invented reused upstream code. The project must preserve required notices, publish source where the license requires it and identify upstream components in its software bill of materials.

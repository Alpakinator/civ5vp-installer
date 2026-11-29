/* msimg32.dll for Civilization V under Proton with PROTON_USE_WOW64=1 (ADR-0024), from the
   CivFanatics thread "Preventing Civ 5 crashes on Linux via Steam launch options" (2026-11-02).
   Beside CivilizationV_DX11.exe, loaded with WINEDLLOVERRIDES="msimg32=n,b".

   Under WoW64 the game gets the whole 4 GB and its memory reaches the top, where a pointer wraps
   past 4 GB and the game crashes at startup. Reserving the top 64 KB keeps anything from being
   placed there. The one function the game takes from msimg32 is forwarded to gdi32.

   msimg32.dll beside this file is the one the thread's author plays with (MD5 676d4ba2…). Built as below it comes out
   with the same code; the bytes differ only where the linker writes its version, a timestamp
   and the import table's layout:
     clang -target i686-pc-windows-msvc -fuse-ld=lld -O2 -nostdlib -fno-stack-protector -mno-stack-arg-probe
       -shared -o msimg32.dll msimg32.c kernel32.lib -Wl,-entry:DllMainCRTStartup,-largeaddressaware */
#pragma comment(linker, "/export:AlphaBlend=gdi32.GdiAlphaBlend")

void *__stdcall VirtualAlloc(void *address, unsigned long size, unsigned long type,
                              unsigned long protect);

#define MEM_RESERVE 0x2000
#define MEM_TOP_DOWN 0x100000
#define PAGE_NOACCESS 1

int __stdcall DllMainCRTStartup(void *instance, unsigned long reason, void *reserved)
{
    if (reason == 1) /* DLL_PROCESS_ATTACH */
        VirtualAlloc(0, 0x10000, MEM_RESERVE | MEM_TOP_DOWN, PAGE_NOACCESS);
    return 1;
}

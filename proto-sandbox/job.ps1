param([int64]$Bytes, [string]$File, [string[]]$Rest)
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class J {
 [StructLayout(LayoutKind.Sequential)] public struct L { public long a,b; public uint Flags; public UIntPtr c,d; public uint e; public UIntPtr f; public uint g,h; public ulong i1,i2,i3,i4,i5,i6; public UIntPtr ProcMem, JobMem, x, y; }
 [DllImport("kernel32",SetLastError=true)] public static extern IntPtr CreateJobObject(IntPtr a, string n);
 [DllImport("kernel32",SetLastError=true)] public static extern bool SetInformationJobObject(IntPtr j,int c, ref L l, int n);
 [DllImport("kernel32",SetLastError=true)] public static extern bool AssignProcessToJobObject(IntPtr j, IntPtr p);
 [DllImport("kernel32")] public static extern IntPtr GetCurrentProcess();
 public static bool Go(long b){ var j=CreateJobObject(IntPtr.Zero,null); var l=new L(); l.Flags=0x200; l.JobMem=(UIntPtr)(ulong)b; return SetInformationJobObject(j,9,ref l,Marshal.SizeOf(l)) && AssignProcessToJobObject(j,GetCurrentProcess()); }
}
'@
"job set: $([J]::Go($Bytes))"
& $File @Rest

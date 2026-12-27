param([string]$Mode)
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class D {
 [StructLayout(LayoutKind.Sequential)] struct SA { public int n; public IntPtr sd; public int inh; }
 [StructLayout(LayoutKind.Sequential,CharSet=CharSet.Unicode)] struct SI { public int cb; public string r,d,t; public int x,y,cx,cy,a,b,c,f; public short w,r2; public IntPtr p,i,o,e; }
 [StructLayout(LayoutKind.Sequential)] struct PI { public IntPtr h,t; public int a,b; }
 [DllImport("advapi32",CharSet=CharSet.Unicode,SetLastError=true)] static extern bool ConvertStringSecurityDescriptorToSecurityDescriptorW(string s,int r,out IntPtr d,IntPtr n);
 [DllImport("user32",CharSet=CharSet.Unicode,SetLastError=true)] static extern IntPtr CreateDesktopW(string n,IntPtr a,IntPtr b,int f,uint acc,ref SA s);
 [DllImport("user32",CharSet=CharSet.Unicode,SetLastError=true)] static extern IntPtr CreateWindowStationW(string n,int f,uint acc,ref SA s);
 [DllImport("user32",SetLastError=true)] static extern bool SetProcessWindowStation(IntPtr h);
 [DllImport("user32")] static extern IntPtr GetProcessWindowStation();
 [DllImport("user32",CharSet=CharSet.Unicode)] static extern bool GetUserObjectInformationW(IntPtr h,int i,StringBuilder b,int n,IntPtr x);
 [DllImport("kernel32",CharSet=CharSet.Unicode,SetLastError=true)] static extern bool CreateProcessW(string a,StringBuilder c,IntPtr p,IntPtr t,bool inh,int f,IntPtr e,string d,ref SI s,out PI pi);
 [DllImport("kernel32")] static extern int WaitForSingleObject(IntPtr h,int ms); [DllImport("kernel32")] static extern IntPtr GetStdHandle(int n);
 [DllImport("kernel32")] static extern bool SetHandleInformation(IntPtr h,int m,int f);
 public static string Go(string mode,string sid,string cmd){
  IntPtr sd; if(!ConvertStringSecurityDescriptorToSecurityDescriptorW("D:(A;;GA;;;"+sid+")(A;;GA;;;SY)(A;;GA;;;AC)S:(ML;;NW;;;LW)",1,out sd,IntPtr.Zero)) return "sddl "+Marshal.GetLastWin32Error();
  var sa=new SA(); sa.n=Marshal.SizeOf(sa); sa.sd=sd; string st="WinSta0"; var old=GetProcessWindowStation();
  if(mode=="winsta"){ var w=CreateWindowStationW(null,0,0x37F|0xF0000,ref sa); if(w==IntPtr.Zero) return "winsta "+Marshal.GetLastWin32Error(); var b=new StringBuilder(200); GetUserObjectInformationW(w,2,b,400,IntPtr.Zero); st=b.ToString(); if(!SetProcessWindowStation(w)) return "set "+Marshal.GetLastWin32Error(); }
  var d=CreateDesktopW("vibe",IntPtr.Zero,IntPtr.Zero,0,0x1FF|0xF0000,ref sa); int err=Marshal.GetLastWin32Error(); SetProcessWindowStation(old); if(d==IntPtr.Zero) return "desktop "+err;
  var si=new SI(); si.cb=Marshal.SizeOf(si); si.d=st+"\\vibe"; si.f=0x100; si.i=GetStdHandle(-10); si.o=GetStdHandle(-11); si.e=GetStdHandle(-12);
  SetHandleInformation(si.o,1,1); SetHandleInformation(si.e,1,1); PI pi;
  if(!CreateProcessW(null,new StringBuilder(cmd),IntPtr.Zero,IntPtr.Zero,true,0,IntPtr.Zero,null,ref si,out pi)) return "process "+Marshal.GetLastWin32Error();
  WaitForSingleObject(pi.h,200000); return "launched on "+si.d; }
}
'@
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
[D]::Go($Mode, $sid, "`"$((Get-Command node).Source)`" drive.mjs $env:O screen")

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
 [DllImport("kernel32")] static extern bool TerminateProcess(IntPtr h,uint c); [DllImport("kernel32")] static extern int WaitForSingleObject(IntPtr h,int ms); [DllImport("kernel32")] static extern IntPtr GetStdHandle(int n);
 [DllImport("kernel32")] static extern bool SetHandleInformation(IntPtr h,int m,int f);
 [StructLayout(LayoutKind.Sequential)] struct SAA { public IntPtr sid; public uint at; }
 [DllImport("advapi32",SetLastError=true)] static extern bool OpenProcessToken(IntPtr p,uint a,out IntPtr t); [DllImport("kernel32")] static extern IntPtr GetCurrentProcess();
 [DllImport("advapi32",SetLastError=true)] static extern bool CreateRestrictedToken(IntPtr t,uint f,int n,SAA[] d,int pn,IntPtr p,int rn,IntPtr r,out IntPtr o);
 [DllImport("advapi32",CharSet=CharSet.Unicode,SetLastError=true)] static extern bool ConvertStringSidToSidW(string s,out IntPtr p);
 [DllImport("advapi32",CharSet=CharSet.Unicode,SetLastError=true)] static extern bool CreateProcessAsUserW(IntPtr tok,string a,StringBuilder c,IntPtr p,IntPtr t,bool inh,int f,IntPtr e,string d,ref SI s,out PI pi);
 [DllImport("advapi32",SetLastError=true)] static extern bool SetTokenInformation(IntPtr t,int c,ref IntPtr v,int n);
 [DllImport("advapi32",SetLastError=true)] static extern bool GetSecurityDescriptorDacl(IntPtr sd,out bool p,out IntPtr acl,out bool d);
 public static string User; public static bool Dacl=true;
 public static string[] Off=new string[0];
 static bool Launch(string cmd,ref SI si,out PI pi){
  if(Off.Length==0) return CreateProcessW(null,new StringBuilder(cmd),IntPtr.Zero,IntPtr.Zero,true,0,IntPtr.Zero,null,ref si,out pi);
  pi=new PI(); IntPtr t,r; OpenProcessToken(GetCurrentProcess(),0xF01FF,out t); var l=new SAA[Off.Length]; for(int i=0;i<l.Length;i++) ConvertStringSidToSidW(Off[i],out l[i].sid);
  if(!CreateRestrictedToken(t,0,l.Length,l,0,IntPtr.Zero,0,IntPtr.Zero,out r)) return false;
  IntPtr sd,acl; bool x,y; ConvertStringSecurityDescriptorToSecurityDescriptorW("D:(A;;GA;;;"+User+")(A;;GA;;;SY)",1,out sd,IntPtr.Zero); GetSecurityDescriptorDacl(sd,out x,out acl,out y); if(Dacl && !SetTokenInformation(r,6,ref acl,IntPtr.Size)) return false;
  return CreateProcessAsUserW(r,null,new StringBuilder(cmd),IntPtr.Zero,IntPtr.Zero,true,0,IntPtr.Zero,null,ref si,out pi); }
 [StructLayout(LayoutKind.Sequential)] struct TML { public IntPtr sid; public uint at; }
 [DllImport("advapi32",SetLastError=true,EntryPoint="SetTokenInformation")] static extern bool SetLabel(IntPtr t,int c,ref TML v,int n);
 public static string Lua(string cmd){ IntPtr t,r; OpenProcessToken(GetCurrentProcess(),0xF01FF,out t); if(!CreateRestrictedToken(t,4,0,null,0,IntPtr.Zero,0,IntPtr.Zero,out r)) return "lua "+Marshal.GetLastWin32Error();
  var l=new TML(); ConvertStringSidToSidW("S-1-16-8192",out l.sid); l.at=0x20; if(!SetLabel(r,25,ref l,Marshal.SizeOf(l)+12)) return "label "+Marshal.GetLastWin32Error();
  IntPtr sd,acl; bool x,y; ConvertStringSecurityDescriptorToSecurityDescriptorW("D:(A;;GA;;;"+User+")(A;;GA;;;SY)",1,out sd,IntPtr.Zero); GetSecurityDescriptorDacl(sd,out x,out acl,out y); SetTokenInformation(r,6,ref acl,IntPtr.Size);
  var si=new SI(); si.cb=Marshal.SizeOf(si); PI pi; si.f=0x100; si.i=GetStdHandle(-10); si.o=GetStdHandle(-11); si.e=GetStdHandle(-12); SetHandleInformation(si.o,1,1); SetHandleInformation(si.e,1,1);
  if(!CreateProcessAsUserW(r,null,new StringBuilder(cmd),IntPtr.Zero,IntPtr.Zero,true,0,IntPtr.Zero,null,ref si,out pi)) return "process "+Marshal.GetLastWin32Error(); WaitForSingleObject(pi.h,400000); return "lua done"; }
 public static string Go(string mode,string sid,string cmd){
  IntPtr sd; if(!ConvertStringSecurityDescriptorToSecurityDescriptorW("D:(A;;GA;;;"+sid+")(A;;GA;;;SY)(A;;GA;;;AC)S:(ML;;NW;;;LW)",1,out sd,IntPtr.Zero)) return "sddl "+Marshal.GetLastWin32Error();
  var sa=new SA(); sa.n=Marshal.SizeOf(sa); sa.sd=sd; string st="WinSta0"; var old=GetProcessWindowStation();
  if(mode=="winsta"){ var w=CreateWindowStationW(null,0,0x37F|0xF0000,ref sa); if(w==IntPtr.Zero) return "winsta "+Marshal.GetLastWin32Error(); var b=new StringBuilder(200); GetUserObjectInformationW(w,2,b,400,IntPtr.Zero); st=b.ToString(); if(!SetProcessWindowStation(w)) return "set "+Marshal.GetLastWin32Error(); }
  var d=CreateDesktopW("vibe",IntPtr.Zero,IntPtr.Zero,0,0x1FF|0xF0000,ref sa); int err=Marshal.GetLastWin32Error(); SetProcessWindowStation(old); if(d==IntPtr.Zero) return "desktop "+err;
  var si=new SI(); si.cb=Marshal.SizeOf(si); si.d=st+"\\vibe"; si.f=0x100; si.i=GetStdHandle(-10); si.o=GetStdHandle(-11); si.e=GetStdHandle(-12);
  SetHandleInformation(si.o,1,1); SetHandleInformation(si.e,1,1); PI pi;
  if(!Launch(cmd,ref si,out pi)) return "process "+Marshal.GetLastWin32Error();
  if(WaitForSingleObject(pi.h,int.Parse(Environment.GetEnvironmentVariable("MAXMS")??"200000"))!=0){ TerminateProcess(pi.h,1); return "launched but hung"; } return "launched on "+si.d; }
}
'@
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$logon = (whoami /logonid | Out-String).Trim()
"set logon $logon"
[D]::User = $sid; [D]::Dacl = !$env:NODACL
if ($env:DROP -eq 'logon') { [D]::Off = @($logon) } elseif ($env:DROP) { [D]::Off = @($logon, 'S-1-5-32-544') }
if ($env:DROP -eq 'nothing') { [D]::Off = @('S-1-5-32-546') }
if ($Mode -eq 'lua') { [D]::Lua("`"$((Get-Command pwsh).Source)`" -NoProfile -File pc.ps1"); exit }
[D]::Go($Mode, $sid, "`"$((Get-Command node).Source)`" drive.mjs $env:O $env:WHAT")

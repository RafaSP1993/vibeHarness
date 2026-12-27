param([string]$Sid)
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Security.AccessControl; using System.Security.Principal;
public static class N {
 [DllImport("user32",CharSet=CharSet.Unicode,SetLastError=true)] static extern IntPtr OpenDesktopW(string n,int f,bool i,uint a);
 [DllImport("user32",SetLastError=true)] static extern bool GetUserObjectSecurity(IntPtr h,ref int si,byte[] b,int n,out int need);
 [DllImport("user32",SetLastError=true)] static extern bool SetUserObjectSecurity(IntPtr h,ref int si,byte[] b);
 [DllImport("kernelbase",CharSet=CharSet.Unicode,SetLastError=true)] static extern bool DeriveCapabilitySidsFromName(string n,out IntPtr g,out int gc,out IntPtr c,out int cc);
 public static string Go(string name){ IntPtr g,c; int gc,cc; if(!DeriveCapabilitySidsFromName(name,out g,out gc,out c,out cc)) return "set derive "+Marshal.GetLastWin32Error(); var sid=new SecurityIdentifier(Marshal.ReadIntPtr(c)).Value; Console.WriteLine("set capability "+sid); var h=OpenDesktopW("Default",0,false,0x60000); if(h==IntPtr.Zero) return "open "+Marshal.GetLastWin32Error();
  int si=4,n; GetUserObjectSecurity(h,ref si,new byte[0],0,out n); var b=new byte[n]; if(!GetUserObjectSecurity(h,ref si,b,n,out n)) return "get "+Marshal.GetLastWin32Error();
  var sd=new RawSecurityDescriptor(b,0); var before=sd.GetSddlForm(AccessControlSections.Access);
  sd.DiscretionaryAcl.InsertAce(0,new CommonAce(AceFlags.None,AceQualifier.AccessDenied,0xF01FF,new SecurityIdentifier(sid),false,null));
  var o=new byte[sd.BinaryLength]; sd.GetBinaryForm(o,0); return SetUserObjectSecurity(h,ref si,o)?"denied; before: "+before:"set "+Marshal.GetLastWin32Error(); }
}
'@
[N]::Go($Sid)

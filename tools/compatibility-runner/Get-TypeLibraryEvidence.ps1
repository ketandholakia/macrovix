#Requires -Version 7.5

param(
    [Parameter(Mandatory)]
    [string[]] $LiteralPath,
    [string[]] $MemberTypes = @()
)

$ErrorActionPreference = 'Stop'
if (-not $IsWindows -or -not [Environment]::Is64BitProcess) {
    throw 'Run this read-only probe in 64-bit PowerShell on Windows.'
}

# Load standalone type-library files only; REGKIND_NONE avoids COM registration.
if (-not ('MacroVix.Feasibility.TypeLibraryEvidence' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;

namespace MacroVix.Feasibility
{
    public sealed record MemberEvidence(string Interface, string Member, string Invocation, string Documentation);

    public sealed record TypeLibraryEvidence(
        string Path, string Name, Guid Id, string Version, string SystemKind, string[] Types,
        MemberEvidence[] Members)
    {
        private const int DoNotRegister = 2;

        [DllImport("oleaut32.dll", CharSet = CharSet.Unicode, ExactSpelling = true, PreserveSig = false)]
        private static extern void LoadTypeLibEx(string path, int registrationKind, out ITypeLib library);

        public static TypeLibraryEvidence Read(string path, string[] memberTypes)
        {
            LoadTypeLibEx(path, DoNotRegister, out ITypeLib library);
            try
            {
                library.GetLibAttr(out IntPtr attributePointer);
                TYPELIBATTR attributes;
                try
                {
                    attributes = Marshal.PtrToStructure<TYPELIBATTR>(attributePointer);
                }
                finally
                {
                    library.ReleaseTLibAttr(attributePointer);
                }

                library.GetDocumentation(-1, out string name, out _, out _, out _);
                var types = new List<string>();
                var members = new List<MemberEvidence>();
                int typeCount = library.GetTypeInfoCount();
                for (int index = 0; index < typeCount; index++)
                {
                    library.GetDocumentation(index, out string typeName, out _, out _, out _);
                    types.Add(typeName);
                    if (Array.Exists(memberTypes, requested => StringComparer.OrdinalIgnoreCase.Equals(requested, typeName)))
                        ReadMembers(library, index, typeName, members);
                }
                return new TypeLibraryEvidence(path, name, attributes.guid,
                    $"{attributes.wMajorVerNum}.{attributes.wMinorVerNum}",
                    attributes.syskind.ToString(), types.ToArray(), members.ToArray());
            }
            finally
            {
                // This standalone process owns the loaded type library; no live application RCW is involved.
                Marshal.ReleaseComObject(library);
            }
        }

        private static void ReadMembers(ITypeLib library, int index, string typeName, List<MemberEvidence> members)
        {
            library.GetTypeInfo(index, out ITypeInfo info);
            try
            {
                info.GetTypeAttr(out IntPtr attributePointer);
                TYPEATTR attributes;
                try { attributes = Marshal.PtrToStructure<TYPEATTR>(attributePointer); }
                finally { info.ReleaseTypeAttr(attributePointer); }
                for (int slot = 0; slot < attributes.cFuncs; slot++)
                {
                    info.GetFuncDesc(slot, out IntPtr functionPointer);
                    try
                    {
                        FUNCDESC function = Marshal.PtrToStructure<FUNCDESC>(functionPointer);
                        info.GetDocumentation(function.memid, out string memberName, out string documentation, out _, out _);
                        members.Add(new(typeName, memberName, function.invkind.ToString(), documentation));
                    }
                    finally { info.ReleaseFuncDesc(functionPointer); }
                }
            }
            finally { Marshal.ReleaseComObject(info); }
        }
    }
}
'@
}

foreach ($path in $LiteralPath) {
    $file = Get-Item -LiteralPath $path
    if ($file -isnot [System.IO.FileInfo] -or $file.Extension -ine '.tlb') {
        throw "Expected a standalone .tlb file: $path"
    }
    [MacroVix.Feasibility.TypeLibraryEvidence]::Read($file.FullName, $MemberTypes)
}

#Requires -Version 7.5
<#
.SYNOPSIS
    Exports a local, canonical CorelDRAW API metadata dataset from installed type
    libraries (T3-08, approved option A: generated locally, never redistributed).

.DESCRIPTION
    Read-only and non-activating. The type libraries are loaded with
    LoadTypeLibEx(REGKIND_NONE) in a standalone 64-bit process: nothing is
    registered, no CoCreateInstance is issued, no CorelDRAW instance is started,
    contacted or inspected, and no VBA is read or executed. Only names, kinds,
    arities and vtable slots are published - help/documentation strings are
    discarded and the dataset records documentationIncluded = false.

    This script is never run by verify.ps1 or CI. Run it explicitly against your
    own qualified installation; the resulting JSON is local machine data and
    must not be committed.

.EXAMPLE
    pwsh -NoProfile -File tools/compatibility-runner/Export-ApiMetadata.ps1

.EXAMPLE
    pwsh -NoProfile -File tools/compatibility-runner/Export-ApiMetadata.ps1 `
        -OutputPath "$env:TEMP\macrovix-api-metadata.json" -ProductVersion 23.5.0.506
#>
param(
    [string[]] $TypeLibraryPath = @('C:\Program Files\Corel\CorelDRAW Graphics Suite 2021\Programs64\TypeLibs\VGCoreAuto.tlb'),
    [string] $ProductVersion = '23.5.0.506',
    [string] $OutputPath = (Join-Path $env:LOCALAPPDATA "com.macrovix.studio/api-metadata/$ProductVersion.json")
)

$ErrorActionPreference = 'Stop'
if (-not $IsWindows -or -not [Environment]::Is64BitProcess) {
    throw 'Run this read-only exporter in 64-bit PowerShell on Windows.'
}
if ($ProductVersion -notmatch '^\d+\.\d+(\.\d+){0,2}$') {
    throw "ProductVersion must look like 23.5.0.506: $ProductVersion"
}

foreach ($path in $TypeLibraryPath) {
    $file = Get-Item -LiteralPath $path
    if ($file.Extension -ine '.tlb') { throw "Expected a standalone .tlb file: $path" }
}

if (-not ('MacroVix.Metadata.ApiMetadataExporter' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Text;

namespace MacroVix.Metadata
{
    // Reads a standalone file type library without registering it and renders the
    // approved metadata subset as canonical JSON. No server is created and no
    // member is invoked; this is a file-format read, not COM automation.
    public static class ApiMetadataExporter
    {
        private const int DoNotRegister = 2;
        private const int MaxNameChars = 255;

        private static readonly string[] IUnknownMembers =
        {
            "QueryInterface", "AddRef", "Release", "GetTypeInfoCount",
            "GetTypeInfo", "GetIDsOfNames", "Invoke"
        };

        [DllImport("oleaut32.dll", CharSet = CharSet.Unicode, ExactSpelling = true, PreserveSig = false)]
        private static extern void LoadTypeLibEx(string path, int registrationKind, out ITypeLib library);

        private sealed class PublishedType
        {
            public string Name = string.Empty;
            public string Kind = string.Empty;
            public List<string> Implements = new List<string>();
            public List<string> Members = new List<string>();
            public SortedSet<(int Slot, string Name)> Ordered = new SortedSet<(int, string)>();
        }

        private sealed class PublishedLibrary
        {
            public string FileName = string.Empty;
            public string Name = string.Empty;
            public string Guid = string.Empty;
            public string Version = string.Empty;
            public string SysKind = string.Empty;
            public int TypeCount;
            public string Sha256 = string.Empty;
        }

        public static string Export(
            string[] paths, string[] sha256, string productVersion, string capturedUtc, string probe)
        {
            if (paths.Length != sha256.Length)
                throw new ArgumentException("One SHA-256 digest per type library is required.");
            var libraries = new List<PublishedLibrary>();
            var types = new Dictionary<string, PublishedType>(StringComparer.OrdinalIgnoreCase);
            foreach (var path in paths)
            {
                int index = Array.IndexOf(paths, path);
                ReadLibrary(path, sha256[index], libraries, types);
            }
            return Render(productVersion, libraries, types.Values.ToList(), capturedUtc, probe);
        }

        private static void ReadLibrary(
            string path, string sha256, List<PublishedLibrary> libraries,
            Dictionary<string, PublishedType> types)
        {
            LoadTypeLibEx(path, DoNotRegister, out ITypeLib library);
            try
            {
                library.GetLibAttr(out IntPtr attributePointer);
                TYPELIBATTR attributes;
                try { attributes = Marshal.PtrToStructure<TYPELIBATTR>(attributePointer); }
                finally { library.ReleaseTLibAttr(attributePointer); }
                library.GetDocumentation(-1, out string libraryName, out _, out _, out _);
                libraries.Add(new PublishedLibrary
                {
                    FileName = System.IO.Path.GetFileName(path),
                    Name = libraryName ?? string.Empty,
                    Guid = attributes.guid.ToString("D"),
                    Version = attributes.wMajorVerNum + "." + attributes.wMinorVerNum,
                    SysKind = attributes.syskind.ToString(),
                    TypeCount = library.GetTypeInfoCount(),
                    Sha256 = sha256
                });
                int count = library.GetTypeInfoCount();
                for (int index = 0; index < count; index++)
                {
                    library.GetTypeInfo(index, out ITypeInfo info);
                    try
                    {
                        library.GetDocumentation(index, out string name, out _, out _, out _);
                        if (!IsPublishedName(name)) continue;
                        info.GetTypeAttr(out IntPtr pointer);
                        TYPEATTR attributes2;
                        try { attributes2 = Marshal.PtrToStructure<TYPEATTR>(pointer); }
                        finally { info.ReleaseTypeAttr(pointer); }
                        string kind = KindOf(attributes2.typekind);
                        if (kind == null) continue;
                        var published = new PublishedType { Name = name, Kind = kind };
                        if (attributes2.typekind == TYPEKIND.TKIND_COCLASS)
                        {
                            for (int implIndex = 0; implIndex < attributes2.cImplTypes; implIndex++)
                            {
                                info.GetImplTypeFlags(implIndex, out IMPLTYPEFLAGS flags);
                                info.GetRefTypeOfImplType(implIndex, out int referenceIndex);
                                info.GetRefTypeInfo(referenceIndex, out ITypeInfo reference);
                                try
                                {
                                    reference.GetDocumentation(-1, out string interfaceName, out _, out _, out _);
                                    if (IsPublishedName(interfaceName) &&
                                        !published.Implements.Contains(interfaceName, StringComparer.OrdinalIgnoreCase))
                                    {
                                        // Default interface first; the remaining interfaces keep their order.
                                        if ((flags & IMPLTYPEFLAGS.IMPLTYPEFLAG_FDEFAULT) != 0)
                                            published.Implements.Insert(0, interfaceName);
                                        else
                                            published.Implements.Add(interfaceName);
                                    }
                                }
                                finally { Marshal.ReleaseComObject(reference); }
                            }
                            // A coclass with no interface and no member carries no API surface.
                            if (published.Implements.Count == 0) continue;
                        }
                        else
                        {
                            ReadMembers(info, attributes2, published);
                        }
                        if (!types.ContainsKey(published.Name)) types.Add(published.Name, published);
                    }
                    finally { Marshal.ReleaseComObject(info); }
                }
            }
            finally
            {
                // This process owns the loaded library; no live application RCW exists.
                Marshal.ReleaseComObject(library);
            }
        }

        private static void ReadMembers(ITypeInfo info, TYPEATTR attributes, PublishedType published)
        {
            for (int slot = 0; slot < attributes.cFuncs; slot++)
            {
                info.GetFuncDesc(slot, out IntPtr pointer);
                try
                {
                    FUNCDESC function = Marshal.PtrToStructure<FUNCDESC>(pointer);
                    // FUNCFLAG_FRESTRICTED = 0x1: not intended for macro/script use.
                    if ((function.wFuncFlags & 1) != 0) continue;
                    info.GetDocumentation(function.memid, out string memberName, out _, out _, out _);
                    if (!IsPublishedName(memberName)) continue;
                    if (IUnknownMembers.Contains(memberName, StringComparer.Ordinal)) continue;
                    if (published.Ordered.Any(entry => string.Equals(entry.Name, memberName, StringComparison.OrdinalIgnoreCase)))
                        continue;
                    int vtableSlot = function.oVft >= 0 ? function.oVft / 8 : slot;
                    published.Ordered.Add((vtableSlot, memberName));
                    published.Members.Add(RenderMember(memberName, function.invkind, function.cParams, vtableSlot));
                }
                finally { info.ReleaseFuncDesc(pointer); }
            }
        }

        private static string KindOf(TYPEKIND kind)
        {
            switch (kind)
            {
                case TYPEKIND.TKIND_COCLASS: return "coclass";
                case TYPEKIND.TKIND_DISPATCH: return "dispatch-interface";
                case TYPEKIND.TKIND_INTERFACE: return "dispatch-interface";
                case TYPEKIND.TKIND_ENUM: return "enum";
                case TYPEKIND.TKIND_RECORD: return "struct";
                case TYPEKIND.TKIND_ALIAS: return "alias";
                default: return null; // modules and unions are not published
            }
        }

        private static bool IsPublishedName(string value)
        {
            if (string.IsNullOrWhiteSpace(value) || value.Length > MaxNameChars) return false;
            foreach (char character in value)
            {
                if (char.IsControl(character) || character == '/' || character == '\\'
                    || character == '<' || character == '>') return false;
            }
            return true;
        }

        private static string RenderMember(string name, INVOKEKIND invocation, short parameterCount, int vtableSlot)
        {
            string kind;
            switch (invocation)
            {
                case INVOKEKIND.INVOKE_FUNC: kind = "func"; break;
                case INVOKEKIND.INVOKE_PROPERTYGET: kind = "property-get"; break;
                case INVOKEKIND.INVOKE_PROPERTYPUT: kind = "property-put"; break;
                case INVOKEKIND.INVOKE_PROPERTYPUTREF: kind = "property-put-ref"; break;
                default: kind = "func"; break;
            }
            return "{\"name\":" + Quote(name) + ",\"invocation\":" + Quote(kind) +
                ",\"parameterCount\":" + parameterCount.ToString(CultureInfo.InvariantCulture) +
                ",\"vtableSlot\":" + vtableSlot.ToString(CultureInfo.InvariantCulture) + "}";
        }

        private static string Render(
            string productVersion, List<PublishedLibrary> libraries, List<PublishedType> types,
            string capturedUtc, string probe)
        {
            var text = new StringBuilder();
            text.Append("{\n");
            text.Append("  \"schemaVersion\": 1,\n");
            text.Append("  \"identity\": {\n");
            text.Append("    \"productVersion\": ").Append(Quote(productVersion)).Append(",\n");
            text.Append("    \"architecture\": \"x64\",\n");
            text.Append("    \"typeLibraries\": [\n");
            for (int index = 0; index < libraries.Count; index++)
            {
                var library = libraries[index];
                text.Append("      {\"fileName\": ").Append(Quote(library.FileName))
                    .Append(", \"name\": ").Append(Quote(library.Name))
                    .Append(", \"guid\": ").Append(Quote(library.Guid))
                    .Append(", \"version\": ").Append(Quote(library.Version))
                    .Append(", \"sysKind\": ").Append(Quote(library.SysKind))
                    .Append(", \"typeCount\": ").Append(library.TypeCount.ToString(CultureInfo.InvariantCulture))
                    .Append(", \"contentSha256\": ").Append(Quote(library.Sha256))
                    .Append(index + 1 < libraries.Count ? "},\n" : "}\n");
            }
            text.Append("    ],\n");
            text.Append("    \"extraction\": {\n");
            text.Append("      \"method\": \"read-only-typelib\",\n");
            text.Append("      \"probe\": ").Append(Quote(probe)).Append(",\n");
            text.Append("      \"capturedUtc\": ").Append(Quote(capturedUtc)).Append(",\n");
            text.Append("      \"documentationIncluded\": false\n");
            text.Append("    }\n");
            text.Append("  },\n");
            text.Append("  \"truncated\": false,\n");
            text.Append("  \"types\": [\n");
            var ordered = types
                .OrderBy(type => Rank(type.Kind))
                .ThenBy(type => type.Name, StringComparer.OrdinalIgnoreCase)
                .ToList();
            for (int index = 0; index < ordered.Count; index++)
            {
                var type = ordered[index];
                text.Append("    {\"name\": ").Append(Quote(type.Name))
                    .Append(", \"kind\": ").Append(Quote(type.Kind))
                    .Append(", \"implements\": [");
                text.Append(string.Join(", ", type.Implements.Select(Quote)));
                text.Append("], \"members\": [");
                text.Append(string.Join(", ", type.Members));
                text.Append(index + 1 < ordered.Count ? "]},\n" : "]}\n");
            }
            text.Append("  ]\n");
            text.Append("}\n");
            return text.ToString();
        }

        private static int Rank(string kind)
        {
            switch (kind)
            {
                case "coclass": return 0;
                case "dispatch-interface": return 1;
                case "enum": return 2;
                case "struct": return 3;
                default: return 4;
            }
        }

        private static string Quote(string value)
        {
            var text = new StringBuilder("\"");
            foreach (char character in value ?? string.Empty)
            {
                switch (character)
                {
                    case '"': text.Append("\\\""); break;
                    case '\\': text.Append("\\\\"); break;
                    case '\n': text.Append("\\n"); break;
                    case '\r': text.Append("\\r"); break;
                    case '\t': text.Append("\\t"); break;
                    default:
                        if (character < 0x20)
                            text.Append("\\u").Append(((int)character).ToString("x4", CultureInfo.InvariantCulture));
                        else
                            text.Append(character);
                        break;
                }
            }
            text.Append('"');
            return text.ToString();
        }
    }
}
'@
}

$digests = foreach ($path in $TypeLibraryPath) {
    (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
}
$capturedUtc = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ')
$json = [MacroVix.Metadata.ApiMetadataExporter]::Export(
    $TypeLibraryPath, $digests, $ProductVersion, $capturedUtc, 'Export-ApiMetadata.ps1@1')

$directory = Split-Path -Parent $OutputPath
if ($directory -and -not (Test-Path -LiteralPath $directory)) {
    New-Item -ItemType Directory -Path $directory -Force | Out-Null
}
Set-Content -LiteralPath $OutputPath -Value $json -Encoding utf8NoBOM

$published = ([regex]::Matches($json, '"kind":')).Count
$members = ([regex]::Matches($json, '"invocation":')).Count
Write-Host "Wrote local API metadata dataset: $OutputPath"
Write-Host "product=$ProductVersion types=$published members=$members libraries=$($TypeLibraryPath.Count) captured=$capturedUtc"
Write-Host 'Local machine data only: never commit the generated dataset.'

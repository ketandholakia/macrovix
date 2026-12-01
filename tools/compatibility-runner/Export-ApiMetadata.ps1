#Requires -Version 7.5
<#
.SYNOPSIS
    Exports a local, canonical CorelDRAW API metadata dataset from installed type
    libraries (T3-09 schema v2, approved option A: generated locally, never redistributed).

.DESCRIPTION
    Read-only and non-activating. The type libraries are loaded with
    LoadTypeLibEx(REGKIND_NONE) in a standalone 64-bit process: nothing is
    registered, no CoCreateInstance is issued, no CorelDRAW instance is started,
    contacted or inspected, and no VBA is read or executed. Names, kinds,
    interface relationships and bounded static descriptors are published;
    help/documentation strings are discarded and the dataset records
    documentationIncluded = false.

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
    [string] $OutputPath = (Join-Path $env:LOCALAPPDATA "com.macrovix.studio/api-metadata/$ProductVersion.json"),
    [string] $DiagnosticsPath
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
$programsDirectory = Split-Path -Parent (Split-Path -Parent $TypeLibraryPath[0])
$corelExecutable = Join-Path $programsDirectory 'CorelDRW.exe'
if (-not (Test-Path -LiteralPath $corelExecutable -PathType Leaf)) {
    throw 'The type library is not beside the expected qualified CorelDRAW executable.'
}
$installedVersion = (Get-Item -LiteralPath $corelExecutable).VersionInfo.ProductVersion
if ($installedVersion -ne $ProductVersion) {
    throw "Installed executable build does not match ProductVersion ($installedVersion)."
}

if (-not ('MacroVix.Metadata.ApiMetadataExporter' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Text;
using System.Text.Json;

namespace MacroVix.Metadata
{
    // Reads a standalone file type library without registering it and renders the
    // approved metadata subset as canonical JSON. No server is created and no
    // member is invoked; this is a file-format read, not COM automation.
    public static class ApiMetadataExporter
    {
        private const int DoNotRegister = 2;
        private const int MaxNameChars = 255;
        private const int MaxTypes = 4096;
        private const int MaxMembersPerType = 512;
        private const int MaxFunctionDescriptorsPerType = 4096;
        private const int MaxVariableDescriptorsPerType = 4096;
        private const int MaxImplementedTypesPerType = 128;
        private const int MaxParametersPerMember = 64;
        private const int MaxDescriptorDepth = 16;
        private static int typeInfosVisited;
        private static int functionDescriptorsVisited;
        private static int membersPublished;
        private static int enumValuesPublished;
        private static int restrictedMembersExcluded;
        private static int invalidMemberNamesExcluded;
        private static int iunknownMembersExcluded;
        private static int parametersDescribed;
        private static int returnsDescribed;
        private static int unsupportedDescriptors;
        private static int caughtDescriptorExceptions;
        private static int typeAttributesAcquired;
        private static int typeAttributesReleased;
        private static int functionDescriptorsAcquired;
        private static int functionDescriptorsReleased;
        private static int variableDescriptorsAcquired;
        private static int variableDescriptorsReleased;
        private static int libraryAttributesAcquired;
        private static int libraryAttributesReleased;
        private static int referencedTypeInfosAcquired;
        private static int referencedTypeInfosReleased;
        private static int typeLibrariesAcquired;
        private static int typeLibrariesReleased;
        private static int typeInfosAcquired;
        private static int typeInfosReleased;
        private static int currentTypeInfoIndex = -1;
        private static int currentMemberIndex = -1;
        private static int currentVariableIndex = -1;
        private static FileStream diagnosticStream;
        private static StreamWriter diagnosticWriter;
        private static int diagnosticLines;
        private static long diagnosticBytes;
        private const int MaxDiagnosticLines = 100000;
        private const long MaxDiagnosticBytes = 16 * 1024 * 1024;
        public static string LastStatistics { get; private set; } = string.Empty;

        public static void ConfigureDiagnostics(string path)
        {
            if (string.IsNullOrWhiteSpace(path))
                throw new ArgumentException("A diagnostic path is required.");
            diagnosticStream = new FileStream(
                path, FileMode.CreateNew, FileAccess.Write, FileShare.Read,
                4096, FileOptions.WriteThrough);
            diagnosticWriter = new StreamWriter(diagnosticStream, new UTF8Encoding(false));
            diagnosticLines = 0;
            diagnosticBytes = 0;
            WriteCheckpoint("diagnostics_started", "none", -1);
        }

        public static void CloseDiagnostics()
        {
            WriteCheckpoint("diagnostics_closed", "none", -1);
            diagnosticWriter?.Dispose();
            diagnosticWriter = null;
            diagnosticStream = null;
        }

        // File.Move without overwrite is the fail-if-exists commit boundary for
        // staged output. A destination created after preflight is never replaced.
        public static void MoveStagedOutput(string stagedPath, string destinationPath)
        {
            File.Move(stagedPath, destinationPath);
        }

        private static void WriteCheckpoint(string stage, string category, int vt)
        {
            if (diagnosticWriter == null || diagnosticLines >= MaxDiagnosticLines ||
                diagnosticBytes >= MaxDiagnosticBytes) return;
            string line = "stage=" + stage +
                ";typeIndex=" + currentTypeInfoIndex.ToString(CultureInfo.InvariantCulture) +
                ";memberIndex=" + currentMemberIndex.ToString(CultureInfo.InvariantCulture) +
                ";variableIndex=" + currentVariableIndex.ToString(CultureInfo.InvariantCulture) +
                ";category=" + category +
                ";vt=" + vt.ToString(CultureInfo.InvariantCulture) +
                ";typeInfos=" + typeInfosVisited.ToString(CultureInfo.InvariantCulture) +
                ";funcVisited=" + functionDescriptorsVisited.ToString(CultureInfo.InvariantCulture) +
                ";funcAcquired=" + functionDescriptorsAcquired.ToString(CultureInfo.InvariantCulture) +
                ";funcReleased=" + functionDescriptorsReleased.ToString(CultureInfo.InvariantCulture) +
                ";typeAttr=" + typeAttributesAcquired.ToString(CultureInfo.InvariantCulture) + "/" +
                    typeAttributesReleased.ToString(CultureInfo.InvariantCulture) +
                ";varDesc=" + variableDescriptorsAcquired.ToString(CultureInfo.InvariantCulture) + "/" +
                    variableDescriptorsReleased.ToString(CultureInfo.InvariantCulture) +
                ";libAttr=" + libraryAttributesAcquired.ToString(CultureInfo.InvariantCulture) + "/" +
                    libraryAttributesReleased.ToString(CultureInfo.InvariantCulture) +
                ";typeInfoRefs=" + typeInfosAcquired.ToString(CultureInfo.InvariantCulture) + "/" +
                    typeInfosReleased.ToString(CultureInfo.InvariantCulture) +
                ";refTypeInfoRefs=" + referencedTypeInfosAcquired.ToString(CultureInfo.InvariantCulture) + "/" +
                    referencedTypeInfosReleased.ToString(CultureInfo.InvariantCulture) +
                ";typeLibRefs=" + typeLibrariesAcquired.ToString(CultureInfo.InvariantCulture) + "/" +
                    typeLibrariesReleased.ToString(CultureInfo.InvariantCulture) +
                ";members=" + membersPublished.ToString(CultureInfo.InvariantCulture) +
                ";enums=" + enumValuesPublished.ToString(CultureInfo.InvariantCulture);
            diagnosticWriter.WriteLine(line);
            diagnosticWriter.Flush();
            diagnosticStream.Flush(true);
            diagnosticLines++;
            diagnosticBytes = diagnosticStream.Position;
        }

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
            public List<(int Slot, string Name, string Json)> Members =
                new List<(int Slot, string Name, string Json)>();
            public List<PublishedEnumMember> EnumMembers = new List<PublishedEnumMember>();
            public string DefaultInterface = null;
            public string DescriptorStatus = "unavailable";
        }

        private sealed class PublishedEnumMember
        {
            public string Name;
            public string Value;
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
            typeInfosVisited = 0;
            functionDescriptorsVisited = 0;
            membersPublished = 0;
            enumValuesPublished = 0;
            ResetDetailedStatistics();
            LastStatistics = string.Empty;
            currentTypeInfoIndex = -1;
            currentMemberIndex = -1;
            currentVariableIndex = -1;
            WriteCheckpoint("export_started", "typelib", -1);
            if (paths.Length != sha256.Length)
                throw new ArgumentException("One SHA-256 digest per type library is required.");
            var libraries = new List<PublishedLibrary>();
            var types = new Dictionary<string, PublishedType>(StringComparer.OrdinalIgnoreCase);
            foreach (var path in paths)
            {
                int index = Array.IndexOf(paths, path);
                ReadLibrary(path, sha256[index], productVersion, libraries, types, true);
            }
            if (functionDescriptorsVisited == 0 || membersPublished == 0)
                throw new InvalidOperationException(
                    "Extraction was incomplete: no callable member descriptors were published.");
            LastStatistics = "typeInfos=" + typeInfosVisited.ToString(CultureInfo.InvariantCulture) +
                ";functionDescriptors=" + functionDescriptorsVisited.ToString(CultureInfo.InvariantCulture) +
                ";members=" + membersPublished.ToString(CultureInfo.InvariantCulture) +
                ";enumValues=" + enumValuesPublished.ToString(CultureInfo.InvariantCulture) +
                ";types=" + types.Count.ToString(CultureInfo.InvariantCulture) +
                DetailedStatistics(types.Values);
            string rendered = Render(productVersion, libraries, types.Values.ToList(), capturedUtc, probe);
            WriteCheckpoint("export_complete", "typelib", -1);
            return rendered;
        }

        // Offline regression entry point used only with a MIDL-generated fixture.
        // It applies the same descriptor reader but deliberately skips CorelDRAW
        // product identity checks; it never registers or activates the typelib.
        public static string ExportSyntheticForTests(string path)
        {
            typeInfosVisited = 0;
            functionDescriptorsVisited = 0;
            membersPublished = 0;
            enumValuesPublished = 0;
            ResetDetailedStatistics();
            LastStatistics = string.Empty;
            currentTypeInfoIndex = -1;
            currentMemberIndex = -1;
            currentVariableIndex = -1;
            WriteCheckpoint("synthetic_export_started", "typelib", -1);
            var libraries = new List<PublishedLibrary>();
            var types = new Dictionary<string, PublishedType>(StringComparer.OrdinalIgnoreCase);
            ReadLibrary(path, new string('0', 64), "0.0", libraries, types, false);
            if (functionDescriptorsVisited == 0 || membersPublished == 0)
                throw new InvalidOperationException(
                    "Synthetic descriptor fixture yielded no callable member descriptors.");
            LastStatistics = "typeInfos=" + typeInfosVisited.ToString(CultureInfo.InvariantCulture) +
                ";functionDescriptors=" + functionDescriptorsVisited.ToString(CultureInfo.InvariantCulture) +
                ";members=" + membersPublished.ToString(CultureInfo.InvariantCulture) +
                ";enumValues=" + enumValuesPublished.ToString(CultureInfo.InvariantCulture) +
                ";types=" + types.Count.ToString(CultureInfo.InvariantCulture) +
                DetailedStatistics(types.Values);
            return Render("0.0", libraries, types.Values.ToList(), "2000-01-01T00:00:00Z",
                "synthetic-midl-fixture");
        }

        public static string CanonicalizeTypesForTests(string fixtureJson)
        {
            using JsonDocument document = JsonDocument.Parse(fixtureJson);
            var types = new List<PublishedType>();
            foreach (JsonElement item in document.RootElement.GetProperty("types").EnumerateArray())
            {
                var type = new PublishedType
                {
                    Name = item.GetProperty("name").GetString(),
                    Kind = item.GetProperty("kind").GetString(),
                    DescriptorStatus = item.GetProperty("descriptorStatus").GetString(),
                    DefaultInterface = item.GetProperty("defaultInterface").ValueKind == JsonValueKind.Null
                        ? null : item.GetProperty("defaultInterface").GetString()
                };
                foreach (JsonElement implemented in item.GetProperty("implements").EnumerateArray())
                    type.Implements.Add(implemented.GetString());
                foreach (JsonElement member in item.GetProperty("members").EnumerateArray())
                    type.Members.Add((
                        member.GetProperty("vtableSlot").GetInt32(),
                        member.GetProperty("name").GetString(),
                        JsonSerializer.Serialize(member)));
                foreach (JsonElement value in item.GetProperty("enumMembers").EnumerateArray())
                    type.EnumMembers.Add(new PublishedEnumMember
                    {
                        Name = value.GetProperty("name").GetString(),
                        Value = value.GetProperty("value").ValueKind == JsonValueKind.Null
                            ? null : value.GetProperty("value").GetString()
                    });
                types.Add(type);
            }
            var ordered = types.OrderBy(type => Rank(type.Kind))
                .ThenBy(type => type.Name, StringComparer.OrdinalIgnoreCase)
                .ThenBy(type => type.Name, StringComparer.Ordinal).ToList();
            return RenderTypes(ordered);
        }

        private static void ReadLibrary(
            string path, string sha256, string productVersion, List<PublishedLibrary> libraries,
            Dictionary<string, PublishedType> types, bool enforceQualifiedIdentity)
        {
            WriteCheckpoint("load_typelib", "file", -1);
            LoadTypeLibEx(path, DoNotRegister, out ITypeLib library);
            if (library == null)
                throw new InvalidOperationException("LoadTypeLibEx returned an empty type-library reference.");
            typeLibrariesAcquired++;
            try
            {
                WriteCheckpoint("get_library_attributes", "TYPELIBATTR", -1);
                library.GetLibAttr(out IntPtr attributePointer);
                if (attributePointer == IntPtr.Zero)
                    throw new InvalidOperationException("The type library returned an empty attribute pointer.");
                libraryAttributesAcquired++;
                TYPELIBATTR attributes;
                try
                {
                    WriteCheckpoint("decode_library_attributes", "TYPELIBATTR", -1);
                    attributes = Marshal.PtrToStructure<TYPELIBATTR>(attributePointer);
                }
                finally
                {
                    library.ReleaseTLibAttr(attributePointer);
                    libraryAttributesReleased++;
                }
                // The prior non-activating inventory read of this file recorded
                // VGCore's embedded typelib version as 23.5. The registry's
                // typelib key version (17.5) is a distinct namespace; validate
                // the embedded identity recorded from the file, not that key.
                if (enforceQualifiedIdentity &&
                    (attributes.syskind != SYSKIND.SYS_WIN64 ||
                    attributes.guid != new Guid("95e23c91-bc5a-49f3-8cd1-1fc515597048") ||
                    attributes.wMajorVerNum != 23 || attributes.wMinorVerNum != 5))
                    throw new InvalidOperationException("Type library identity does not match the qualified 23.5.0.506 x64 automation baseline.");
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
                if (count > MaxTypes)
                    throw new InvalidOperationException("Type library exceeds the approved type-count bound.");
                for (int index = 0; index < count; index++)
                {
                    currentTypeInfoIndex = index;
                    currentMemberIndex = -1;
                    currentVariableIndex = -1;
                    typeInfosVisited++;
                    WriteCheckpoint("get_type_info", "ITypeInfo", -1);
                    library.GetTypeInfo(index, out ITypeInfo info);
                    if (info == null)
                        throw new InvalidOperationException("The type library returned an empty type-info reference.");
                    typeInfosAcquired++;
                    try
                    {
                        library.GetDocumentation(index, out string name, out _, out _, out _);
                        if (!IsPublishedName(name)) continue;
                        WriteCheckpoint("get_type_attributes", "TYPEATTR", -1);
                        info.GetTypeAttr(out IntPtr pointer);
                        if (pointer == IntPtr.Zero)
                            throw new InvalidOperationException("ITypeInfo returned an empty TYPEATTR pointer.");
                        typeAttributesAcquired++;
                        TYPEATTR attributes2;
                        try
                        {
                            WriteCheckpoint("decode_type_attributes", "TYPEATTR", -1);
                            attributes2 = Marshal.PtrToStructure<TYPEATTR>(pointer);
                        }
                        finally
                        {
                            info.ReleaseTypeAttr(pointer);
                            typeAttributesReleased++;
                        }
                        if (attributes2.cFuncs < 0 || attributes2.cVars < 0 ||
                            attributes2.cImplTypes < 0 ||
                            attributes2.cFuncs > MaxFunctionDescriptorsPerType ||
                            attributes2.cVars > MaxVariableDescriptorsPerType ||
                            attributes2.cImplTypes > MaxImplementedTypesPerType)
                            throw new InvalidOperationException("Type info exceeds an approved descriptor-count bound.");
                        string kind = KindOf(attributes2.typekind);
                        if (kind == null) continue;
                        var published = new PublishedType { Name = name, Kind = kind };
                        if (attributes2.typekind == TYPEKIND.TKIND_COCLASS ||
                            attributes2.typekind == TYPEKIND.TKIND_DISPATCH ||
                            attributes2.typekind == TYPEKIND.TKIND_INTERFACE)
                        {
                            for (int implIndex = 0; implIndex < attributes2.cImplTypes; implIndex++)
                            {
                                WriteCheckpoint("get_impl_type_flags", "HREFTYPE", -1);
                                info.GetImplTypeFlags(implIndex, out IMPLTYPEFLAGS flags);
                                info.GetRefTypeOfImplType(implIndex, out int referenceIndex);
                                WriteCheckpoint("resolve_impl_type", "HREFTYPE", referenceIndex);
                                info.GetRefTypeInfo(referenceIndex, out ITypeInfo reference);
                                if (reference == null)
                                    throw new InvalidOperationException("ITypeInfo returned an empty referenced type-info reference.");
                                referencedTypeInfosAcquired++;
                                try
                                {
                                    reference.GetDocumentation(-1, out string interfaceName, out _, out _, out _);
                                    if (IsPublishedName(interfaceName) &&
                                        !published.Implements.Contains(interfaceName, StringComparer.OrdinalIgnoreCase))
                                    {
                                        // Default interface first; the remaining interfaces keep their order.
                                        if ((flags & IMPLTYPEFLAGS.IMPLTYPEFLAG_FDEFAULT) != 0)
                                        {
                                            published.Implements.Insert(0, interfaceName);
                                            published.DefaultInterface = interfaceName;
                                        }
                                        else
                                            published.Implements.Add(interfaceName);
                                    }
                                }
                                finally
                                {
                                    Marshal.ReleaseComObject(reference);
                                    referencedTypeInfosReleased++;
                                }
                            }
                            // A coclass with no default interface carries no safe API relation.
                            if (attributes2.typekind == TYPEKIND.TKIND_COCLASS &&
                                published.DefaultInterface == null) continue;
                        }
                        if (attributes2.typekind == TYPEKIND.TKIND_ENUM)
                        {
                            ReadEnumMembers(info, attributes2, published);
                        }
                        else if (attributes2.typekind == TYPEKIND.TKIND_DISPATCH ||
                                 attributes2.typekind == TYPEKIND.TKIND_INTERFACE)
                        {
                            // Interfaces also carry their own function descriptors.
                            // Relationship discovery above must not bypass this scan.
                            ReadMembers(info, attributes2, published);
                        }
                        if (!types.ContainsKey(published.Name)) types.Add(published.Name, published);
                    }
                    finally
                    {
                        Marshal.ReleaseComObject(info);
                        typeInfosReleased++;
                        WriteCheckpoint("release_type_info", "ITypeInfo", -1);
                    }
                }
            }
            finally
            {
                // This process owns the loaded library; no live application RCW exists.
                Marshal.ReleaseComObject(library);
                typeLibrariesReleased++;
                WriteCheckpoint("release_typelib", "ITypeLib", -1);
            }
        }

        private static void ReadMembers(ITypeInfo info, TYPEATTR attributes, PublishedType published)
        {
            for (int slot = 0; slot < attributes.cFuncs; slot++)
            {
                currentMemberIndex = slot;
                WriteCheckpoint("get_function_descriptor", "FUNCDESC", -1);
                info.GetFuncDesc(slot, out IntPtr pointer);
                if (pointer == IntPtr.Zero)
                    throw new InvalidOperationException("ITypeInfo returned an empty FUNCDESC pointer.");
                functionDescriptorsAcquired++;
                try
                {
                    functionDescriptorsVisited++;
                    WriteCheckpoint("decode_function_descriptor", "FUNCDESC", -1);
                    FUNCDESC function = Marshal.PtrToStructure<FUNCDESC>(pointer);
                    if (function.cParams < 0 || function.cParams > MaxParametersPerMember)
                        throw new InvalidOperationException("Member exceeds the approved parameter-count bound.");
                    if (function.cParamsOpt < -1 || function.cParamsOpt > function.cParams)
                        throw new InvalidOperationException("Member has an invalid optional-parameter count.");
                    if (function.cParams > 0 && function.lprgelemdescParam == IntPtr.Zero)
                        throw new InvalidOperationException("Member parameter descriptors are missing.");
                    // FUNCFLAG_FRESTRICTED = 0x1: not intended for macro/script use.
                    if ((function.wFuncFlags & 1) != 0)
                    {
                        restrictedMembersExcluded++;
                        continue;
                    }
                    info.GetDocumentation(function.memid, out string memberName, out _, out _, out _);
                    if (!IsPublishedName(memberName))
                    {
                        invalidMemberNamesExcluded++;
                        continue;
                    }
                    if (IUnknownMembers.Contains(memberName, StringComparer.Ordinal))
                    {
                        iunknownMembersExcluded++;
                        continue;
                    }
                    int vtableSlot = function.oVft >= 0 ? function.oVft / IntPtr.Size : slot;
                    if (vtableSlot > 4096 || published.Members.Count >= MaxMembersPerType)
                        throw new InvalidOperationException("Interface exceeds the approved member-count bound.");
                    published.Members.Add((
                        vtableSlot,
                        memberName,
                        RenderMember(info, function, memberName, vtableSlot)));
                    membersPublished++;
                    published.DescriptorStatus = "available";
                }
                finally
                {
                    info.ReleaseFuncDesc(pointer);
                    functionDescriptorsReleased++;
                }
            }
        }

        private static void ReadEnumMembers(ITypeInfo info, TYPEATTR attributes, PublishedType published)
        {
            for (int slot = 0; slot < attributes.cVars; slot++)
            {
                currentVariableIndex = slot;
                WriteCheckpoint("get_variable_descriptor", "VARDESC", -1);
                info.GetVarDesc(slot, out IntPtr pointer);
                if (pointer == IntPtr.Zero)
                    throw new InvalidOperationException("ITypeInfo returned an empty VARDESC pointer.");
                variableDescriptorsAcquired++;
                try
                {
                    WriteCheckpoint("decode_variable_descriptor", "VARDESC", -1);
                    VARDESC variable = Marshal.PtrToStructure<VARDESC>(pointer);
                    info.GetDocumentation(variable.memid, out string name, out _, out _, out _);
                    if (!IsPublishedName(name))
                    {
                        invalidMemberNamesExcluded++;
                        continue;
                    }
                    object value = null;
                    if (variable.varkind == VARKIND.VAR_CONST && variable.desc.lpvarValue != IntPtr.Zero)
                    {
                        // lpvarValue is a borrowed VARIANT* owned by this VARDESC.
                        // Marshal only the documented scalar enum constant; the
                        // VARDESC remains held until ReleaseVarDesc in finally.
                        WriteCheckpoint("decode_enum_variant", "VARIANT", -1);
                        value = Marshal.GetObjectForNativeVariant(variable.desc.lpvarValue);
                    }
                    string numeric = value == null ? null : Convert.ToString(value, CultureInfo.InvariantCulture);
                    published.EnumMembers.Add(new PublishedEnumMember { Name = name, Value = numeric });
                    enumValuesPublished++;
                    published.DescriptorStatus = "available";
                }
                finally
                {
                    info.ReleaseVarDesc(pointer);
                    variableDescriptorsReleased++;
                }
            }
        }

        private static string RenderMember(ITypeInfo info, FUNCDESC function, string name, int vtableSlot)
        {
            string invocation;
            switch (function.invkind)
            {
                case INVOKEKIND.INVOKE_FUNC: invocation = "func"; break;
                case INVOKEKIND.INVOKE_PROPERTYGET: invocation = "property-get"; break;
                case INVOKEKIND.INVOKE_PROPERTYPUT: invocation = "property-put"; break;
                case INVOKEKIND.INVOKE_PROPERTYPUTREF: invocation = "property-put-ref"; break;
                default: invocation = "func"; break;
            }
            var names = new string[function.cParams + 1];
            try { info.GetNames(function.memid, names, names.Length, out int actual); }
            catch
            {
                caughtDescriptorExceptions++;
                names[0] = name;
            }
            var parameters = new List<string>();
            for (int index = 0; index < function.cParams; index++)
            {
                parametersDescribed++;
                int elementSize = Marshal.SizeOf<ELEMDESC>();
                int offset = checked(index * elementSize);
                IntPtr elementPointer = IntPtr.Add(function.lprgelemdescParam, offset);
                WriteCheckpoint("decode_parameter_element", "ELEMDESC/PARAMDESC", -1);
                ELEMDESC element = Marshal.PtrToStructure<ELEMDESC>(elementPointer);
                PARAMFLAG flags = element.desc.paramdesc.wParamFlags;
                bool isIn = (flags & PARAMFLAG.PARAMFLAG_FIN) != 0;
                bool isOut = (flags & PARAMFLAG.PARAMFLAG_FOUT) != 0;
                string direction = isIn && isOut ? "in-out" : isOut ? "out" : isIn ? "in" : "unknown";
                bool? optional = (flags & (PARAMFLAG.PARAMFLAG_FOPT | PARAMFLAG.PARAMFLAG_FHASDEFAULT)) != 0
                    ? (bool?)true : null;
                string parameterName = index + 1 < names.Length ? names[index + 1] : null;
                parameters.Add("{\"name\":" + (IsPublishedName(parameterName) ? Quote(parameterName) : "null") +
                    ",\"typeDescriptor\":" + RenderType(info, element.tdesc, 0, new HashSet<IntPtr>()) +
                    ",\"direction\":" + Quote(direction) +
                    ",\"optional\":" + (optional.HasValue ? optional.Value.ToString().ToLowerInvariant() : "null") + "}");
            }
            string accessor = function.invkind == INVOKEKIND.INVOKE_FUNC ? "null" : Quote(name);
            bool hasReturn = function.invkind == INVOKEKIND.INVOKE_FUNC ||
                function.invkind == INVOKEKIND.INVOKE_PROPERTYGET;
            if (hasReturn) returnsDescribed++;
            return "{\"name\":" + Quote(name) + ",\"invocation\":" + Quote(invocation) +
                ",\"parameterCount\":" + function.cParams.ToString(CultureInfo.InvariantCulture) +
                ",\"vtableSlot\":" + vtableSlot.ToString(CultureInfo.InvariantCulture) +
                ",\"descriptorStatus\":\"available\",\"parameters\":[" + string.Join(",", parameters) +
                "],\"returnType\":" + (hasReturn
                    ? RenderType(info, function.elemdescFunc.tdesc, 0, new HashSet<IntPtr>())
                    : "{\"kind\":\"unavailable\"}") +
                ",\"accessorGroup\":" + accessor + "}";
        }

        // lpValue overlays three different native union members. It is a pointer
        // only for VT_PTR / VT_SAFEARRAY; for VT_USERDEFINED it contains the
        // 32-bit HREFTYPE scalar, even in this x64 process.
        private static int DecodeHRefType(IntPtr unionValue)
        {
            return IntPtr.Size == 4
                ? unionValue.ToInt32()
                : unchecked((int)(uint)unionValue.ToInt64());
        }

        public static int DecodeHRefTypeForTests(long rawValue)
        {
            return DecodeHRefType(new IntPtr(rawValue));
        }

        private static string RenderNestedType(
            ITypeInfo info,
            IntPtr nestedPointer,
            int depth,
            HashSet<IntPtr> activePointers,
            bool isSafeArray)
        {
            string category = isSafeArray ? "SAFEARRAY element TYPEDESC" : "pointer target TYPEDESC";
            if (nestedPointer == IntPtr.Zero)
                return Unsupported("null " + category);
            if (!activePointers.Add(nestedPointer))
                return Unsupported("cyclic " + category);
            try
            {
                WriteCheckpoint("decode_nested_typedesc", category, -1);
                TYPEDESC nested = Marshal.PtrToStructure<TYPEDESC>(nestedPointer);
                string value = RenderType(info, nested, depth + 1, activePointers);
                return isSafeArray
                    ? "{\"kind\":\"array\",\"value\":" + value + "}"
                    : "{\"kind\":\"pointer\",\"value\":" + value + "}";
            }
            finally
            {
                activePointers.Remove(nestedPointer);
            }
        }

        private static string RenderType(
            ITypeInfo info,
            TYPEDESC descriptor,
            int depth,
            HashSet<IntPtr> activePointers)
        {
            if (depth > MaxDescriptorDepth)
                return Unsupported("descriptor nesting limit");
            short vt = descriptor.vt;
            string category = vt switch
            {
                26 => "VT_PTR",
                27 => "VT_SAFEARRAY",
                28 => "VT_CARRAY",
                29 => "VT_USERDEFINED",
                _ => "primitive-or-unsupported"
            };
            WriteCheckpoint("decode_typedesc", category, vt);
            if (vt == 26) // VT_PTR
                return RenderNestedType(info, descriptor.lpValue, depth, activePointers, false);
            if (vt == 27) // VT_SAFEARRAY
                return RenderNestedType(info, descriptor.lpValue, depth, activePointers, true);
            if (vt == 28)
                return Unsupported("fixed C-array descriptor (ARRAYDESC not decoded)");
            if (vt == 29) // VT_USERDEFINED: href to a type info in the same typelib
            {
                int referenceType = DecodeHRefType(descriptor.lpValue);
                WriteCheckpoint("resolve_user_defined", "HREFTYPE", referenceType);
                try
                {
                    info.GetRefTypeInfo(referenceType, out ITypeInfo referenced);
                    if (referenced == null)
                        return "{\"kind\":\"unavailable\"}";
                    referencedTypeInfosAcquired++;
                    try
                    {
                        referenced.GetDocumentation(-1, out string referencedName, out _, out _, out _);
                        return IsPublishedName(referencedName)
                            ? "{\"kind\":\"user-defined\",\"value\":" + Quote(referencedName) + "}"
                            : "{\"kind\":\"unavailable\"}";
                    }
                    finally
                    {
                        Marshal.ReleaseComObject(referenced);
                        referencedTypeInfosReleased++;
                    }
                }
                catch (COMException)
                {
                    caughtDescriptorExceptions++;
                    WriteCheckpoint("user_defined_unavailable", "HREFTYPE", referenceType);
                    return "{\"kind\":\"unavailable\"}";
                }
            }
            string primitive = PrimitiveName(vt);
            return primitive == null ? Unsupported("VARTYPE " + vt)
                : "{\"kind\":\"primitive\",\"value\":" + Quote(primitive) + "}";
        }

        private static string Unsupported(string reason)
        {
            unsupportedDescriptors++;
            return "{\"kind\":\"unsupported\",\"value\":" + Quote(reason) + "}";
        }

        private static void ResetDetailedStatistics()
        {
            restrictedMembersExcluded = 0;
            invalidMemberNamesExcluded = 0;
            iunknownMembersExcluded = 0;
            parametersDescribed = 0;
            returnsDescribed = 0;
            unsupportedDescriptors = 0;
            caughtDescriptorExceptions = 0;
            typeAttributesAcquired = 0;
            typeAttributesReleased = 0;
            functionDescriptorsAcquired = 0;
            functionDescriptorsReleased = 0;
            variableDescriptorsAcquired = 0;
            variableDescriptorsReleased = 0;
            libraryAttributesAcquired = 0;
            libraryAttributesReleased = 0;
            referencedTypeInfosAcquired = 0;
            referencedTypeInfosReleased = 0;
            typeLibrariesAcquired = 0;
            typeLibrariesReleased = 0;
            typeInfosAcquired = 0;
            typeInfosReleased = 0;
        }

        private static string DetailedStatistics(IEnumerable<PublishedType> types)
        {
            int relationships = types.Sum(type => type.Implements.Count);
            int membersExcluded = restrictedMembersExcluded + invalidMemberNamesExcluded +
                iunknownMembersExcluded;
            return ";membersExcluded=" + membersExcluded.ToString(CultureInfo.InvariantCulture) +
                ";membersExcludedRestricted=" + restrictedMembersExcluded.ToString(CultureInfo.InvariantCulture) +
                ";membersExcludedInvalidName=" + invalidMemberNamesExcluded.ToString(CultureInfo.InvariantCulture) +
                ";membersExcludedIUnknown=" + iunknownMembersExcluded.ToString(CultureInfo.InvariantCulture) +
                ";parametersDescribed=" + parametersDescribed.ToString(CultureInfo.InvariantCulture) +
                ";returnsDescribed=" + returnsDescribed.ToString(CultureInfo.InvariantCulture) +
                ";unsupportedDescriptors=" + unsupportedDescriptors.ToString(CultureInfo.InvariantCulture) +
                ";caughtDescriptorExceptions=" + caughtDescriptorExceptions.ToString(CultureInfo.InvariantCulture) +
                ";interfaceRelationships=" + relationships.ToString(CultureInfo.InvariantCulture) +
                ";typeAttr=" + typeAttributesAcquired.ToString(CultureInfo.InvariantCulture) + "/" +
                    typeAttributesReleased.ToString(CultureInfo.InvariantCulture) +
                ";funcDesc=" + functionDescriptorsAcquired.ToString(CultureInfo.InvariantCulture) + "/" +
                    functionDescriptorsReleased.ToString(CultureInfo.InvariantCulture) +
                ";varDesc=" + variableDescriptorsAcquired.ToString(CultureInfo.InvariantCulture) + "/" +
                    variableDescriptorsReleased.ToString(CultureInfo.InvariantCulture) +
                ";libAttr=" + libraryAttributesAcquired.ToString(CultureInfo.InvariantCulture) + "/" +
                    libraryAttributesReleased.ToString(CultureInfo.InvariantCulture) +
                ";refTypeInfo=" + referencedTypeInfosAcquired.ToString(CultureInfo.InvariantCulture) + "/" +
                    referencedTypeInfosReleased.ToString(CultureInfo.InvariantCulture) +
                ";typeInfo=" + typeInfosAcquired.ToString(CultureInfo.InvariantCulture) + "/" +
                    typeInfosReleased.ToString(CultureInfo.InvariantCulture) +
                ";typeLib=" + typeLibrariesAcquired.ToString(CultureInfo.InvariantCulture) + "/" +
                    typeLibrariesReleased.ToString(CultureInfo.InvariantCulture);
        }

        private static string PrimitiveName(short vt)
        {
            switch (vt)
            {
                case 0: return "Empty"; case 1: return "Null"; case 2: return "Integer";
                case 3: return "Long"; case 4: return "Single"; case 5: return "Double";
                case 6: return "Currency"; case 7: return "Date"; case 8: return "String";
                case 9: return "Dispatch"; case 11: return "Boolean"; case 12: return "Variant";
                case 13: return "Unknown"; case 14: return "Decimal";
                case 16: return "Signed Byte"; case 17: return "Byte"; case 18: return "Unsigned Integer";
                case 19: return "Unsigned Long"; case 20: return "LongLong";
                case 21: return "Unsigned LongLong"; case 22: return "Integer";
                case 23: return "Unsigned Integer"; default: return null;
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
                ",\"vtableSlot\":" + vtableSlot.ToString(CultureInfo.InvariantCulture) +
                ",\"descriptorStatus\":\"unavailable\",\"parameters\":[],\"returnType\":{\"kind\":\"unavailable\"},\"accessorGroup\":null}";
        }

        private static string Render(
            string productVersion, List<PublishedLibrary> libraries, List<PublishedType> types,
            string capturedUtc, string probe)
        {
            var text = new StringBuilder();
            text.Append("{\n");
            text.Append("  \"schemaVersion\": 2,\n");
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
            var ordered = types
                .OrderBy(type => Rank(type.Kind))
                .ThenBy(type => type.Name, StringComparer.OrdinalIgnoreCase)
                .ThenBy(type => type.Name, StringComparer.Ordinal)
                .ToList();
            string typesJson = RenderTypes(ordered);
            byte[] hash = System.Security.Cryptography.SHA256.HashData(Encoding.UTF8.GetBytes(typesJson));
            string contentHash = BitConverter.ToString(hash).Replace("-", string.Empty).ToLowerInvariant();
            text.Append("  \"types\": ").Append(typesJson).Append(",\n");
            text.Append("  \"contentHash\": ").Append(Quote(contentHash)).Append('\n');
            text.Append("}\n");
            return text.ToString();
        }

        // Field order matches ApiType/ApiMember declaration order in metadata.rs;
        // this compact canonical array is the content-hash input.
        private static string RenderTypes(List<PublishedType> types)
        {
            var rows = new List<string>();
            foreach (var type in types)
            {
                var enumMembers = type.EnumMembers
                    .OrderBy(value => value.Name, StringComparer.OrdinalIgnoreCase)
                    .ThenBy(value => value.Name, StringComparer.Ordinal)
                    .Select(value => "{\"name\":" + Quote(value.Name) + ",\"value\":" +
                        (value.Value == null ? "null" : Quote(value.Value)) + "}")
                    .ToList();
                var members = type.Members
                    .OrderBy(value => value.Slot)
                    .ThenBy(value => value.Name, StringComparer.OrdinalIgnoreCase)
                    .ThenBy(value => value.Name, StringComparer.Ordinal)
                    .Select(value => value.Json)
                    .ToList();
                rows.Add("{\"name\":" + Quote(type.Name) +
                    ",\"kind\":" + Quote(type.Kind) +
                    ",\"implements\":[" + string.Join(",", type.Implements.Select(Quote)) + "]" +
                    ",\"members\":[" + string.Join(",", members) + "]" +
                    ",\"enumMembers\":[" + string.Join(",", enumMembers) + "]" +
                    ",\"defaultInterface\":" + (type.DefaultInterface == null ? "null" : Quote(type.DefaultInterface)) +
                    ",\"descriptorStatus\":" + Quote(type.DescriptorStatus) + "}");
            }
            return "[" + string.Join(",", rows) + "]";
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
$outputDirectory = Split-Path -Parent $OutputPath
if (-not $outputDirectory) { $outputDirectory = (Get-Location).Path }
if (-not (Test-Path -LiteralPath $outputDirectory)) {
    New-Item -ItemType Directory -Path $outputDirectory -Force | Out-Null
}
if (-not $DiagnosticsPath) {
    $DiagnosticsPath = Join-Path $outputDirectory (
        (Split-Path -Leaf $OutputPath) + '.' + [guid]::NewGuid().ToString('N') + '.diagnostics.log')
}
[MacroVix.Metadata.ApiMetadataExporter]::ConfigureDiagnostics($DiagnosticsPath)
try {
    $json = [MacroVix.Metadata.ApiMetadataExporter]::Export(
        $TypeLibraryPath, $digests, $ProductVersion, $capturedUtc, 'Export-ApiMetadata.ps1@1')
}
finally {
    [MacroVix.Metadata.ApiMetadataExporter]::CloseDiagnostics()
}

$dataset = $json | ConvertFrom-Json
$publishedTypes = @($dataset.types).Count
$publishedMembers = @($dataset.types | ForEach-Object { $_.members }).Count
$publishedParameters = @($dataset.types | ForEach-Object { $_.members } |
    ForEach-Object { $_.parameters }).Count
$publishedReturns = @($dataset.types | ForEach-Object { $_.members } |
    Where-Object { $_.returnType.kind -ne 'unavailable' }).Count
$publishedEnums = @($dataset.types | ForEach-Object { $_.enumMembers }).Count
$interfaceRelationships = @($dataset.types | ForEach-Object { $_.implements }).Count

$directory = Split-Path -Parent $OutputPath
if (-not $directory) { $directory = (Get-Location).Path }
$stagedPath = Join-Path $directory ((Split-Path -Leaf $OutputPath) + '.' + [guid]::NewGuid().ToString('N') + '.staged')
try {
    [System.IO.File]::WriteAllText($stagedPath, $json, [System.Text.UTF8Encoding]::new($false))
    [MacroVix.Metadata.ApiMetadataExporter]::MoveStagedOutput($stagedPath, $OutputPath)
}
finally {
    if (Test-Path -LiteralPath $stagedPath) {
        Remove-Item -LiteralPath $stagedPath -Force
    }
}

Write-Host "Wrote local API metadata dataset: $OutputPath"
Write-Host "Descriptor diagnostics: $DiagnosticsPath"
Write-Host "product=$ProductVersion types=$publishedTypes members=$publishedMembers parameters=$publishedParameters returns=$publishedReturns enumValues=$publishedEnums interfaceRelationships=$interfaceRelationships libraries=$($TypeLibraryPath.Count) captured=$capturedUtc"
Write-Host "extraction=$([MacroVix.Metadata.ApiMetadataExporter]::LastStatistics)"
Write-Host 'Local machine data only: never commit the generated dataset.'

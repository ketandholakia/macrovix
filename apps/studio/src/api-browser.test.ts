import { describe, expect, it } from "vitest";
import {
  declaredTypeOf,
  getMetadataProductVersion,
  memberAccessAt,
  setMetadataProductVersion,
} from "./metadata-api";
import {
  formatTypeDescriptor,
  propertyAccessorGroups,
  searchApiMembers,
  searchApiTypes,
  staticInspection,
  type ApiDataset,
} from "./api-browser";

const fixture: ApiDataset = {
  schemaVersion: 2,
  identity: {
    productVersion: "23.5.0.506",
    architecture: "x64",
    extraction: { method: "read-only-typelib", documentationIncluded: false },
    typeLibraries: [{ guid: "fixture-guid", contentSha256: "a".repeat(64) }],
  },
  truncated: false,
  types: [
    {
      name: "IExampleDocument",
      kind: "dispatch-interface",
      implements: [],
      defaultInterface: null,
      descriptorStatus: "available",
      enumMembers: [],
      members: [
        {
          name: "CollectExamples",
          invocation: "func",
          parameterCount: 2,
          vtableSlot: 7,
          descriptorStatus: "available",
          parameters: [
            { name: "filter", typeDescriptor: { kind: "primitive", value: "Long" }, direction: "in", optional: true },
            { name: "items", typeDescriptor: { kind: "array", value: { kind: "user-defined", value: "IExampleShape" } }, direction: "out", optional: null },
          ],
          returnType: { kind: "primitive", value: "Boolean" },
          accessorGroup: null,
        },
        {
          name: "Name",
          invocation: "property-get",
          parameterCount: 0,
          vtableSlot: 8,
          descriptorStatus: "available",
          parameters: [],
          returnType: { kind: "primitive", value: "String" },
          accessorGroup: "Name",
        },
        {
          name: "Name",
          invocation: "property-put",
          parameterCount: 1,
          vtableSlot: 9,
          descriptorStatus: "available",
          parameters: [{ name: "value", typeDescriptor: { kind: "primitive", value: "String" }, direction: "in", optional: false }],
          returnType: { kind: "unavailable" },
          accessorGroup: "Name",
        },
      ],
    },
    {
      name: "cdrUnit",
      kind: "enum",
      implements: [],
      defaultInterface: null,
      descriptorStatus: "available",
      enumMembers: [{ name: "cdrUnitMillimeter", value: "1" }],
      members: [],
    },
  ],
};

describe("API metadata browser and static inspector helpers", () => {
  it("searches types deterministically with type-kind filtering and a hard result cap", () => {
    expect(searchApiTypes(fixture, "unit", "enum").map((type) => type.name)).toEqual(["cdrUnit"]);
    const original = fixture.types[0]!;
    const large: ApiDataset = {
      ...fixture,
      types: Array.from({ length: 125 }, (_, index): typeof original => ({
        ...original,
        name: `Type${index.toString().padStart(3, "0")}`,
      })),
    };
    expect(searchApiTypes(large, "type")).toHaveLength(100);
    expect(searchApiTypes(large, "type").map((type) => type.name)[0]).toBe("Type000");
  });

  it("searches members by kind and keeps canonical type/member traversal", () => {
    expect(searchApiMembers(fixture, "name", "property-get").map(({ member }) => member.name)).toEqual(["Name"]);
    expect(searchApiMembers(fixture, "coll").map(({ type }) => type.name)).toEqual(["IExampleDocument"]);
  });

  it("formats array and unavailable descriptors without inventing types", () => {
    expect(formatTypeDescriptor(fixture.types[0]!.members[0]!.parameters[1]!.typeDescriptor)).toBe("IExampleShape[]");
    expect(formatTypeDescriptor({ kind: "unavailable" })).toBe("Type information unavailable");
  });

  it("groups property Get/Let/Set accessors as one static property", () => {
    const groups = propertyAccessorGroups(fixture.types[0]!.members);
    expect(groups.find(([name]) => name === "Name")?.[1].map((member) => member.invocation))
      .toEqual(["property-get", "property-put"]);
  });

  it("preserves workspace resolution precedence and has no runtime values", () => {
    const workspace = staticInspection(fixture.types[0]!, "doc", "IExampleDocument", "recorded-evidence", "resolved");
    expect(workspace.type).toBeUndefined();
    expect(workspace.runtimeInspection).toBe(false);
    const unresolved = staticInspection(fixture.types[0]!, "doc", "IExampleDocument", "recorded-evidence", "unresolved");
    expect(unresolved.type?.name).toBe("IExampleDocument");
    expect(unresolved.runtimeInspection).toBe(false);
  });

  it("infers only explicit declared types for metadata assistance", () => {
    const source = "Private doc As IExampleDocument\nSub Run()\n  doc.CollectExamples(\nEnd Sub";
    expect(declaredTypeOf(source, "doc")).toBe("IExampleDocument");
    expect(declaredTypeOf(source, "unknown")).toBeUndefined();
    expect(memberAccessAt(source, 3, "  doc.CollectExamples(".length))
      .toEqual({ receiver: "doc", member: "CollectExamples" });
  });

  it("shares the API Browser's bounded target version with language assistance", () => {
    setMetadataProductVersion("23.5.0.507");
    expect(getMetadataProductVersion()).toBe("23.5.0.507");
    setMetadataProductVersion("not-a-version");
    expect(getMetadataProductVersion()).toBe("23.5.0.507");
    setMetadataProductVersion("23.5.0.506");
  });
});

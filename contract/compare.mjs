import ts from "typescript";

const NOTHING = ts.TypeFlags.Null | ts.TypeFlags.Undefined | ts.TypeFlags.Void;
const SCALAR_FLAGS = { string: ts.TypeFlags.StringLike, number: ts.TypeFlags.NumberLike, boolean: ts.TypeFlags.BooleanLike };

function partsOf(type) {
  return type.isUnion() ? type.types : [type];
}

function accepts(type, flag) {
  return partsOf(type).some((part) => part.flags & flag);
}

export function camelCase(name) {
  return name.replace(/_(\w)/g, (_, letter) => letter.toUpperCase());
}

export function createComparer(checker) {
  const problems = [];
  const unchecked = [];
  const seen = new Set();

  function propertiesOf(type, node) {
    return new Map(
      checker.getPropertiesOfType(type).map((symbol) => [
        symbol.name,
        { isOptional: Boolean(symbol.flags & ts.SymbolFlags.Optional), type: checker.getTypeOfSymbolAtLocation(symbol, node) },
      ]),
    );
  }

  function compareFields(fields, type, context) {
    const { node, toRust, at } = context;
    const properties = propertiesOf(type, node);
    for (const field of fields) {
      const property = properties.get(field.name);
      properties.delete(field.name);
      const rust = field.type();
      const here = { ...context, at: `${at}.${field.name}` };
      if (!property) {
        if (toRust && !field.serde.default && rust.kind !== "option") problems.push(`${here.at}: Rust needs this field, TypeScript does not send it`);
        continue;
      }
      const canBeMissing = property.isOptional || accepts(property.type, ts.TypeFlags.Undefined);
      if (toRust && canBeMissing && !field.serde.default && rust.kind !== "option") {
        problems.push(`${here.at}: Rust needs this field, TypeScript can leave it out`);
      }
      if (!toRust && field.serde.skip_serializing_if && !canBeMissing) problems.push(`${here.at}: Rust can leave this field out, TypeScript needs it`);
      compare(rust, property.type, { ...here, canBeMissing });
    }
    for (const [name, { isOptional }] of properties) {
      if (toRust) problems.push(`${at}.${name}: TypeScript sends this field, Rust does not know it`);
      else problems.push(`${at}.${name}: TypeScript reads this field${isOptional ? " (optional)" : ""}, Rust does not send it`);
    }
  }

  function compareEnum(rust, type, context) {
    const { toRust, at } = context;
    const tags = rust.variants.map(({ tag }) => tag);
    const parts = partsOf(type);
    if (!rust.tagName && rust.variants.some(({ fields }) => fields.length)) {
      problems.push(`${at}: the enum ${rust.name} has variants with fields and no serde tag, TypeScript cannot read it as ${checker.typeToString(type)}`);
      return;
    }
    if (rust.tagName) {
      const tagOf = (part) => propertiesOf(part, context.node).get(rust.tagName)?.type.value;
      for (const part of parts) {
        const variant = rust.variants.find(({ tag }) => tag === tagOf(part));
        if (!variant) problems.push(`${at}: Rust has no ${rust.name} variant "${tagOf(part)}", it has ${tags.join(", ")}`);
        else compareFields([{ name: rust.tagName, serde: {}, type: () => ({ kind: "any" }) }, ...variant.fields], part, { ...context, at: `${at}(${variant.tag})` });
      }
      const known = parts.map(tagOf);
      if (!toRust) for (const tag of tags.filter((tag) => !known.includes(tag))) problems.push(`${at}: Rust sends "${tag}", TypeScript does not know it`);
      return;
    }
    if (parts.some((part) => part.flags & ts.TypeFlags.String)) {
      if (toRust) problems.push(`${at}: TypeScript can send each string, Rust accepts only ${tags.join(", ")}`);
      return;
    }
    const values = parts.map((part) => part.value);
    const wrong = toRust ? values.filter((value) => !tags.includes(value)) : tags.filter((tag) => !values.includes(tag));
    for (const value of wrong) {
      problems.push(`${at}: ${toRust ? `TypeScript sends "${value}", Rust accepts only ${tags.join(", ")}` : `Rust sends "${value}", TypeScript knows only ${values.join(", ")}`}`);
    }
  }

  function compare(rust, type, context) {
    const { at, node, toRust, canBeMissing = false } = context;
    const inside = { ...context, canBeMissing: false };
    if (rust.kind === "any" || accepts(type, ts.TypeFlags.Any)) return;
    if (accepts(type, ts.TypeFlags.Unknown)) {
      unchecked.push(`${at}: TypeScript type unknown`);
      return;
    }
    if (rust.kind === "option") {
      if (!toRust && !accepts(type, NOTHING) && !canBeMissing) problems.push(`${at}: Rust can send null, TypeScript does not expect it`);
      compare(rust.item(), type, { ...inside, isOption: true });
      return;
    }
    if (rust.kind === "nothing") {
      if (!accepts(type, NOTHING)) problems.push(`${at}: Rust sends nothing, TypeScript expects ${checker.typeToString(type)}`);
      return;
    }
    if (toRust && !context.isOption && accepts(type, ts.TypeFlags.Null)) problems.push(`${at}: TypeScript can send null, Rust does not accept it`);
    const solid = checker.getNonNullableType(type);
    if (solid.flags & ts.TypeFlags.Never) return;
    const next = { at, node, toRust };
    const wrongKind = () => problems.push(`${at}: Rust has ${rust.name ?? rust.kind}, TypeScript has ${checker.typeToString(solid)}`);
    if (SCALAR_FLAGS[rust.kind]) {
      if (!partsOf(solid).every((part) => part.flags & SCALAR_FLAGS[rust.kind])) wrongKind();
      else if (rust.kind === "string" && partsOf(solid).every((part) => part.isStringLiteral())) unchecked.push(`${at}: Rust has String for ${checker.typeToString(solid)}`);
      return;
    }
    if (rust.kind === "enum") {
      compareEnum(rust, solid, next);
      return;
    }
    if (rust.kind === "list" || rust.kind === "tuple") {
      const items = checker.isArrayType(solid) || checker.isTupleType(solid) ? checker.getTypeArguments(solid) : null;
      if (!items || (rust.kind === "tuple" && items.length !== rust.items.length)) wrongKind();
      else items.forEach((item, index) => compare(rust.kind === "list" ? rust.item() : rust.items[index](), item, { ...next, at: `${at}[]` }));
      return;
    }
    if (rust.kind === "map") {
      const value = checker.getIndexTypeOfType(solid, ts.IndexKind.String);
      if (value) compare(rust.item(), value, { ...next, at: `${at}{}` });
      else unchecked.push(`${at}: Rust map, TypeScript ${checker.typeToString(solid)}`);
      return;
    }
    const key = `${rust.name}:${solid.id}:${toRust}`;
    if (seen.has(key)) return;
    seen.add(key);
    if (toRust ? !rust.isDeserialized : !rust.isSerialized) throw new Error(`${at}: ${rust.name} has no derived serde trait.`);
    if (!(solid.flags & ts.TypeFlags.Object)) wrongKind();
    else compareFields(rust.fields, solid, next);
  }

  return { compare, compareFields, problems, unchecked };
}

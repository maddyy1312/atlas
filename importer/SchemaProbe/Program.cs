// Authored schema reader. Game assemblies are opened as metadata, never executed.
using Mono.Cecil;
using System.Text.Json;
using ICSharpCode.Decompiler;
using ICSharpCode.Decompiler.CSharp;
using ICSharpCode.Decompiler.TypeSystem;
if (args.Length != 2) throw new ArgumentException("SchemaProbe <Managed/Assembly-CSharp.dll> <output evidence directory>");
var input = Path.GetFullPath(args[0]); var output = Path.GetFullPath(args[1]); Directory.CreateDirectory(output);
var resolver = new DefaultAssemblyResolver(); resolver.AddSearchDirectory(Path.GetDirectoryName(input));
using var assembly = AssemblyDefinition.ReadAssembly(input, new ReaderParameters { AssemblyResolver = resolver });
IEnumerable<TypeDefinition> Types(IEnumerable<TypeDefinition> roots) { foreach (var t in roots) { yield return t; foreach (var child in Types(t.NestedTypes)) yield return child; } }
var types = Types(assembly.MainModule.Types).ToList();
foreach (var name in new[] { "TechType", "BiomeType" }) {
 var t = types.Single(t => t.Name == name && t.IsEnum);
 File.WriteAllText(Path.Combine(output, name + ".cs"), "public enum " + name + "\n{\n" + string.Join("\n",t.Fields.Where(f=>f.HasConstant).Select(f=>"    " + f.Name + " = " + Convert.ToInt64(f.Constant) + ",")) + "\n}\n");
}
bool Has(TypeDefinition t, string marker, HashSet<string>? seen=null) { seen ??= new(); if (!seen.Add(t.FullName)) return false; if (t.Name == marker || t.Interfaces.Any(i=>i.InterfaceType.Name == marker)) return true; try { return t.BaseType != null && Has(t.BaseType.Resolve(),marker,seen); } catch { return false; } }
var hierarchy = new Dictionary<string,string[]>();
foreach (var marker in new[] { "IHandTarget", "Pickupable", "Creature", "Plantable" }) hierarchy[marker] = types.Where(t=>Has(t,marker)).Select(t=>t.Name).Distinct().OrderBy(n=>n).ToArray();
File.WriteAllText(Path.Combine(output,"object-component-hierarchy.json"), JsonSerializer.Serialize(hierarchy));
var settings = new DecompilerSettings { ThrowOnAssemblyResolveErrors = false };
var decompiler = new CSharpDecompiler(input, settings);
File.WriteAllText(Path.Combine(output,"hazards-CrashedShipExploder.cs"), decompiler.DecompileTypeAsString(new FullTypeName("CrashedShipExploder")));
Console.WriteLine("Generated enum, interaction hierarchy, and hazard-code evidence from selected game.");

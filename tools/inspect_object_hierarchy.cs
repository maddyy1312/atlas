using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json;
using Mono.Cecil;
var a=AssemblyDefinition.ReadAssembly(args[0]);
IEnumerable<TypeDefinition> Types(IEnumerable<TypeDefinition> roots) {foreach(var t in roots){yield return t;foreach(var n in Types(t.NestedTypes))yield return n;}}
bool Has(TypeDefinition t,string marker,HashSet<string> seen=null){seen??=new();if(!seen.Add(t.FullName))return false;if(t.Name==marker)return true;foreach(var i in t.Interfaces)if(i.InterfaceType.Name==marker)return true;try{if(t.BaseType!=null&&Has(t.BaseType.Resolve(),marker,seen))return true;}catch{}return false;}
Console.Write(JsonSerializer.Serialize(new Dictionary<string,string[]> { ["IHandTarget"]=Types(a.MainModule.Types).Where(t=>Has(t,"IHandTarget")).Select(t=>t.Name).Distinct().OrderBy(n=>n).ToArray(), ["Pickupable"]=Types(a.MainModule.Types).Where(t=>Has(t,"Pickupable")).Select(t=>t.Name).Distinct().OrderBy(n=>n).ToArray(), ["Creature"]=Types(a.MainModule.Types).Where(t=>Has(t,"Creature")).Select(t=>t.Name).Distinct().OrderBy(n=>n).ToArray(), ["Plantable"]=Types(a.MainModule.Types).Where(t=>Has(t,"Plantable")).Select(t=>t.Name).Distinct().OrderBy(n=>n).ToArray() }));

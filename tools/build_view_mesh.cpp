// Build a compact indexed 3D viewing mesh from extracted terrain triangles.
// Vertex clustering bounds GPU storage; source geometry is never inferred from a height map.
#include "terrain_mesh_io.h"
#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <sstream>
#include <stdexcept>
#include <string>
#include <vector>
#include <utility>
using namespace std;
struct V {double x=0,y=0,z=0; V operator-(V b)const{return{x-b.x,y-b.y,z-b.z};}};
V cross(V a,V b){return{a.y*b.z-a.z*b.y,a.z*b.x-a.x*b.z,a.x*b.y-a.y*b.x};}
struct Key {int x,y,z; bool operator==(const Key& b)const{return x==b.x&&y==b.y&&z==b.z;}};
struct Hash {size_t operator()(Key k)const{return size_t(uint32_t(k.x)*73856093u)^size_t(uint32_t(k.y)*19349663u)^size_t(uint32_t(k.z)*83492791u);}};
struct Vertex {V sum,normal;uint64_t count=0;};
struct Face {array<uint32_t,3> ids;bool operator==(const Face& b)const{return ids==b.ids;}};
struct FaceHash {size_t operator()(const Face& f)const{return size_t(f.ids[0])*73856093u ^ size_t(f.ids[1])*19349663u ^ size_t(f.ids[2])*83492791u;}};
// Flat lookup tables avoid one heap allocation and pointer chase per cell/face.
// Rehashing preserves assigned IDs; insertion order and geometry sums are unchanged.
template<class T,class H> class FlatIndex {
 struct Slot {T key;uint32_t value=UINT32_MAX;};
 vector<Slot> slots;size_t count=0;
 static size_t hash(const T& key){uint64_t h=H{}(key);h^=h>>30;h*=0xbf58476d1ce4e5b9ULL;h^=h>>27;h*=0x94d049bb133111ebULL;return size_t(h^(h>>31));}
 void grow(){auto old=std::move(slots);slots.resize(old.empty()?65536:old.size()*2);for(auto& item:old)if(item.value!=UINT32_MAX){size_t i=hash(item.key)&(slots.size()-1);while(slots[i].value!=UINT32_MAX)i=(i+1)&(slots.size()-1);slots[i]=item;}}
 public:
 uint32_t intern(const T& key,uint32_t next,bool& added){
  if(slots.empty()||(count+1)*10>slots.size()*7)grow();
  size_t i=hash(key)&(slots.size()-1);while(slots[i].value!=UINT32_MAX){if(slots[i].key==key){added=false;return slots[i].value;}i=(i+1)&(slots.size()-1);}
  slots[i].key=key;slots[i].value=next;count++;added=true;return next;
 }
};
void write32(ostream& f,uint32_t v){for(int i=0;i<4;i++)f.put(char(v>>(i*8)));}
void writef(ostream& f,float v){uint32_t bits;memcpy(&bits,&v,4);write32(f,bits);}
string json(const string& value){string s="\"";for(unsigned char c:value){if(c=='\\'||c=='\"'){s+='\\';s+=c;}else if(c<32){const char* h="0123456789abcdef";s+="\\u00";s+=h[c>>4];s+=h[c&15];}else s+=c;}return s+'\"';}
struct Mesh {
 double cell; V lo,hi; FlatIndex<Key,Hash> cells; vector<Vertex> vertices; vector<uint32_t> indices; uint64_t source=0; FlatIndex<Face,FaceHash> seen;
 explicit Mesh(double value):cell(value){}
 void triangle(V a,V b,V c,double ny){
   source++;V n=cross(b-a,c-a);double length=sqrt(n.x*n.x+n.y*n.y+n.z*n.z);if(length<1e-12)return;
   if(n.y*ny<0){n.x=-n.x;n.y=-n.y;n.z=-n.z;swap(b,c);}n={n.x/length,n.y/length,n.z/length};
   array<V,3> points={a,b,c};array<uint32_t,3> ids;
   for(int j=0;j<3;j++){
    V p=points[j];if(!isfinite(p.x)||!isfinite(p.y)||!isfinite(p.z)||abs(p.x)>10000||abs(p.y)>10000||abs(p.z)>10000)throw runtime_error("Invalid terrain vertex");
    Key k{int(floor(p.x/cell)),int(floor(p.y/cell)),int(floor(p.z/cell))};bool added;
    ids[j]=cells.intern(k,uint32_t(vertices.size()),added);
    if(added){if(vertices.size()>=10000000)throw runtime_error("3D mesh exceeds viewing budget");vertices.push_back({});}
    auto& v=vertices[ids[j]];v.sum.x+=p.x;v.sum.y+=p.y;v.sum.z+=p.z;v.normal.x+=n.x;v.normal.y+=n.y;v.normal.z+=n.z;v.count++;
   }
   if(ids[0]==ids[1]||ids[1]==ids[2]||ids[0]==ids[2])return;
   Face face{ids};sort(face.ids.begin(),face.ids.end());bool added;seen.intern(face,0,added);if(!added)return;
   if(indices.size()>=36000000)throw runtime_error("3D mesh exceeds viewing budget");indices.insert(indices.end(),ids.begin(),ids.end());
  }

 void write(const filesystem::path& target){
 if(indices.empty())throw runtime_error("No viewable terrain triangles");
 filesystem::create_directories(target.parent_path());ofstream out(target,ios::binary);out.write("ATLAS3D1",8);write32(out,vertices.size());write32(out,indices.size());
 lo={1e9,1e9,1e9};hi={-1e9,-1e9,-1e9};vector<array<float,6>> data;data.reserve(vertices.size());
 for(auto& v:vertices){V p{v.sum.x/v.count,v.sum.y/v.count,v.sum.z/v.count};double n=sqrt(v.normal.x*v.normal.x+v.normal.y*v.normal.y+v.normal.z*v.normal.z);n=max(n,1e-9);data.push_back({float(p.x),float(p.y),float(p.z),float(v.normal.x/n),float(v.normal.y/n),float(v.normal.z/n)});lo={min(lo.x,p.x),min(lo.y,p.y),min(lo.z,p.z)};hi={max(hi.x,p.x),max(hi.y,p.y),max(hi.z,p.z)};}
 // Averaging a cell can reverse a small triangle. Resolve final winding after positions settle.
 for(size_t i=0;i<indices.size();i+=3){auto a=data[indices[i]],b=data[indices[i+1]],c=data[indices[i+2]];V n=cross(V{b[0]-a[0],b[1]-a[1],b[2]-a[2]},V{c[0]-a[0],c[1]-a[1],c[2]-a[2]});if(n.x*(a[3]+b[3]+c[3])+n.y*(a[4]+b[4]+c[4])+n.z*(a[5]+b[5]+c[5])<0)swap(indices[i+1],indices[i+2]);}
 for(double f:{lo.x,lo.y,lo.z,hi.x,hi.y,hi.z})writef(out,f);for(auto v:data)for(float f:v)writef(out,f);for(uint32_t i:indices)write32(out,i);if(!out)throw runtime_error("Cannot write 3D mesh");

 }
};
int main(int argc,char**argv){try{
 if(argc<3)throw runtime_error("build_view_mesh <mesh-list|-> <output directory> [cell metres] [--tiles directory --detail metres]");
 double cell=8,detail=1;string tiles;int arg=3;if(arg<argc&&string(argv[arg]).rfind("--",0)!=0)cell=stod(argv[arg++]);
 while(arg<argc){string flag=argv[arg++];if(arg>=argc)throw runtime_error("Missing mesh option value");if(flag=="--tiles")tiles=argv[arg++];else if(flag=="--detail")detail=stod(argv[arg++]);else throw runtime_error("Unknown mesh option");}
 if(!isfinite(cell)||cell<1||cell>32||!isfinite(detail)||detail<.25||detail>32)throw runtime_error("Invalid view mesh detail");
 ifstream filelist;if(string(argv[1])!="-"){filelist.open(argv[1]);if(!filelist)throw runtime_error("Cannot read mesh list");}istream& list=string(argv[1])=="-"?cin:filelist;
 Mesh overview(cell);uint64_t meshes=0;string path;vector<string> tileRecords;
 while(getline(list,path)){
  Mesh tile(detail);auto triangle=[&](V a,V b,V c,double ny){overview.triangle(a,b,c,ny);if(!tiles.empty())tile.triangle(a,b,c,ny);};
  if(filesystem::path(path).extension()==".atlasmesh"){
   read_terrain_triangles(path,[&](const float* values){triangle({values[0],values[1],values[2]},{values[3],values[4],values[5]},{values[6],values[7],values[8]},values[9]+values[10]+values[11]);});
  }else{
   int cx,cy,cz;string name=filesystem::path(path).stem().string();if(sscanf(name.c_str(),"Chunk-%d-%d-%d",&cx,&cy,&cz)!=3)throw runtime_error("Invalid Mini2 chunk name");
   ifstream f(path);if(!f)throw runtime_error("Cannot read mesh");vector<V> points;string line;
   while(getline(f,line)){
    const char* text=line.c_str();while(*text==' '||*text=='\t')text++;
    if(line.size()>2&&text[0]=='v'&&(text[1]==' '||text[1]=='\t')){text+=2;V v;v.x=terrain_number(text);v.y=terrain_number(text);v.z=terrain_number(text);points.push_back({(cx*32-v.x)*4-2048,(cy*32+v.y)*4-3040,(cz*32+v.z)*4-2048});}
    else if(line.size()>2&&text[0]=='f'&&(text[1]==' '||text[1]=='\t')){text+=2;array<V,3> p;for(int j=0;j<3;j++){int id=terrain_index(text);if(id>=int(points.size()))throw runtime_error("Invalid OBJ face");p[j]=points[id];terrain_token_end(text);}triangle(p[0],p[1],p[2],0);}
   }
  }

  if(!tiles.empty()&&!tile.indices.empty()){
   string key=filesystem::path(path).stem().string();filesystem::path target=filesystem::path(tiles)/(key+".bin");if(filesystem::exists(target)||filesystem::exists(target.string()+".z"))throw runtime_error("Duplicate tile key");tile.write(target);
   ostringstream record;record<<"{\"key\":"<<json(key)<<",\"file\":"<<json(filesystem::relative(target,argv[2]).generic_string())<<",\"cell_metres\":"<<detail<<",\"source_triangles\":"<<tile.source<<",\"vertices\":"<<tile.vertices.size()<<",\"indices\":"<<tile.indices.size()<<",\"triangles\":"<<tile.indices.size()/3<<",\"bounds\":["<<tile.lo.x<<","<<tile.lo.y<<","<<tile.lo.z<<","<<tile.hi.x<<","<<tile.hi.y<<","<<tile.hi.z<<"]}";tileRecords.push_back(record.str());
  }
  meshes++;if(string(argv[1])=="-")cout<<"{\"consumed\":"<<json(path)<<"}"<<endl;
 }
 overview.write(filesystem::path(argv[2])/"terrain.bin");
 ofstream report(filesystem::path(argv[2])/"index.json");report<<"{\"version\":1,\"cell_metres\":"<<cell<<",\"source_triangles\":"<<overview.source<<",\"vertices\":"<<overview.vertices.size()<<",\"triangles\":"<<overview.indices.size()/3<<",\"meshes\":"<<meshes;
 if(!tiles.empty()){report<<",\"detail_metres\":"<<detail<<",\"tiles\":[";for(size_t i=0;i<tileRecords.size();i++){if(i)report<<",";report<<tileRecords[i];}report<<"]";}report<<"}";if(!report)throw runtime_error("Cannot write 3D index");return 0;
}catch(const exception& e){cerr<<e.what()<<'\n';return 1;}}

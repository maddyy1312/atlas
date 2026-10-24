// Build a compact indexed 3D viewing mesh from extracted terrain triangles.
// Vertex clustering bounds GPU storage; source geometry is never inferred from a height map.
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
#include <unordered_map>
#include <unordered_set>
#include <vector>
using namespace std;
struct V {double x=0,y=0,z=0; V operator-(V b)const{return{x-b.x,y-b.y,z-b.z};}};
V cross(V a,V b){return{a.y*b.z-a.z*b.y,a.z*b.x-a.x*b.z,a.x*b.y-a.y*b.x};}
struct Key {int x,y,z; bool operator==(const Key& b)const{return x==b.x&&y==b.y&&z==b.z;}};
struct Hash {size_t operator()(Key k)const{return size_t(uint32_t(k.x)*73856093u)^size_t(uint32_t(k.y)*19349663u)^size_t(uint32_t(k.z)*83492791u);}};
struct Vertex {V sum,normal;uint64_t count=0;};
struct Face {array<uint32_t,3> ids;bool operator==(const Face& b)const{return ids==b.ids;}};
struct FaceHash {size_t operator()(const Face& f)const{return size_t(f.ids[0])*73856093u ^ size_t(f.ids[1])*19349663u ^ size_t(f.ids[2])*83492791u;}};
uint32_t u32(istream& f){unsigned char b[4];if(!f.read((char*)b,4))throw runtime_error("Truncated triangle stream");return uint32_t(b[0])|uint32_t(b[1])<<8|uint32_t(b[2])<<16|uint32_t(b[3])<<24;}
void write32(ostream& f,uint32_t v){for(int i=0;i<4;i++)f.put(char(v>>(i*8)));}
void writef(ostream& f,float v){uint32_t bits;memcpy(&bits,&v,4);write32(f,bits);}
string json(const string& value){string s="\"";for(unsigned char c:value){if(c=='\\'||c=='\"'){s+='\\';s+=c;}else if(c<32){const char* h="0123456789abcdef";s+="\\u00";s+=h[c>>4];s+=h[c&15];}else s+=c;}return s+'\"';}
int main(int argc,char**argv){try{
 if(argc!=3&&argc!=4)throw runtime_error("build_view_mesh <mesh-list|-> <output mesh3d directory> [cell metres]");
 double cell=argc==4?stod(argv[3]):8; if(!isfinite(cell)||cell<1||cell>32)throw runtime_error("Invalid view mesh detail");
 ifstream filelist; if(string(argv[1])!="-"){filelist.open(argv[1]);if(!filelist)throw runtime_error("Cannot read mesh list");}istream& list=string(argv[1])=="-"?cin:filelist;
 unordered_map<Key,uint32_t,Hash> cells; vector<Vertex> vertices;vector<uint32_t> indices;uint64_t source=0,meshes=0;string path;unordered_set<Face,FaceHash> seen;
 while(getline(list,path)){
  auto triangle=[&](V a,V b,V c,double ny){
   source++;V n=cross(b-a,c-a);double length=sqrt(n.x*n.x+n.y*n.y+n.z*n.z);if(length<1e-12)return;
   if(n.y*ny<0){n.x=-n.x;n.y=-n.y;n.z=-n.z;swap(b,c);}n={n.x/length,n.y/length,n.z/length};
   array<V,3> points={a,b,c};array<uint32_t,3> ids;
   for(int j=0;j<3;j++){
    V p=points[j];if(!isfinite(p.x)||!isfinite(p.y)||!isfinite(p.z)||abs(p.x)>10000||abs(p.y)>10000||abs(p.z)>10000)throw runtime_error("Invalid terrain vertex");
    Key k{int(floor(p.x/cell)),int(floor(p.y/cell)),int(floor(p.z/cell))};auto found=cells.find(k);
    if(found==cells.end()){if(vertices.size()>=10000000)throw runtime_error("3D mesh exceeds viewing budget");uint32_t id=vertices.size();cells.emplace(k,id);vertices.push_back({});ids[j]=id;}else ids[j]=found->second;
    auto& v=vertices[ids[j]];v.sum.x+=p.x;v.sum.y+=p.y;v.sum.z+=p.z;v.normal.x+=n.x;v.normal.y+=n.y;v.normal.z+=n.z;v.count++;
   }
   if(ids[0]==ids[1]||ids[1]==ids[2]||ids[0]==ids[2])return;
   Face face{ids};sort(face.ids.begin(),face.ids.end());if(!seen.insert(face).second)return;
   if(indices.size()>=36000000)throw runtime_error("3D mesh exceeds viewing budget");indices.insert(indices.end(),ids.begin(),ids.end());
  };
  if(filesystem::path(path).extension()==".atlasmesh"){
   ifstream f(path,ios::binary);char magic[8];if(!f.read(magic,8)||string(magic,8)!="ATLASM01")throw runtime_error("Invalid terrain stream");uint64_t count=u32(f);count|=uint64_t(u32(f))<<32;
   if(count>(UINT64_MAX-16)/48||filesystem::file_size(path)!=16+count*48)throw runtime_error("Truncated terrain stream");
   for(uint64_t i=0;i<count;i++){unsigned char bytes[48];if(!f.read((char*)bytes,48))throw runtime_error("Truncated triangle");float values[12];for(int j=0;j<12;j++){uint32_t bits=uint32_t(bytes[4*j])|uint32_t(bytes[4*j+1])<<8|uint32_t(bytes[4*j+2])<<16|uint32_t(bytes[4*j+3])<<24;memcpy(&values[j],&bits,4);if(!isfinite(values[j]))throw runtime_error("Invalid triangle");}triangle({values[0],values[1],values[2]},{values[3],values[4],values[5]},{values[6],values[7],values[8]},values[9]+values[10]+values[11]);}
  }else{
   int cx,cy,cz;string name=filesystem::path(path).stem().string();if(sscanf(name.c_str(),"Chunk-%d-%d-%d",&cx,&cy,&cz)!=3)throw runtime_error("Invalid Mini2 chunk name");
   ifstream f(path);if(!f)throw runtime_error("Cannot read mesh");vector<V> points;string line;
   while(getline(f,line)){istringstream in(line);string kind;in>>kind;if(kind=="v"){V v;if(!(in>>v.x>>v.y>>v.z))throw runtime_error("Invalid OBJ vertex");points.push_back({(cx*32-v.x)*4-2048,(cy*32+v.y)*4-3040,(cz*32+v.z)*4-2048});}else if(kind=="f"){array<V,3> p;for(int j=0;j<3;j++){string token;in>>token;int id=stoi(token.substr(0,token.find('/')))-1;if(id<0||id>=int(points.size()))throw runtime_error("Invalid OBJ face");p[j]=points[id];}triangle(p[0],p[1],p[2],0);}}
  }
  meshes++;if(string(argv[1])=="-")cout<<"{\"consumed\":"<<json(path)<<"}"<<endl;
 }
 if(indices.empty())throw runtime_error("No viewable terrain triangles");
 filesystem::create_directories(argv[2]);ofstream out(filesystem::path(argv[2])/"terrain.bin",ios::binary);out.write("ATLAS3D1",8);write32(out,vertices.size());write32(out,indices.size());
 V lo{1e9,1e9,1e9},hi{-1e9,-1e9,-1e9};vector<array<float,6>> data;data.reserve(vertices.size());
 for(auto& v:vertices){V p{v.sum.x/v.count,v.sum.y/v.count,v.sum.z/v.count};double n=sqrt(v.normal.x*v.normal.x+v.normal.y*v.normal.y+v.normal.z*v.normal.z);n=max(n,1e-9);data.push_back({float(p.x),float(p.y),float(p.z),float(v.normal.x/n),float(v.normal.y/n),float(v.normal.z/n)});lo={min(lo.x,p.x),min(lo.y,p.y),min(lo.z,p.z)};hi={max(hi.x,p.x),max(hi.y,p.y),max(hi.z,p.z)};}
 // Averaging a cell can reverse a small triangle. Resolve final winding after positions settle.
 for(size_t i=0;i<indices.size();i+=3){auto a=data[indices[i]],b=data[indices[i+1]],c=data[indices[i+2]];V n=cross(V{b[0]-a[0],b[1]-a[1],b[2]-a[2]},V{c[0]-a[0],c[1]-a[1],c[2]-a[2]});if(n.x*(a[3]+b[3]+c[3])+n.y*(a[4]+b[4]+c[4])+n.z*(a[5]+b[5]+c[5])<0)swap(indices[i+1],indices[i+2]);}
 for(double f:{lo.x,lo.y,lo.z,hi.x,hi.y,hi.z})writef(out,f);for(auto v:data)for(float f:v)writef(out,f);for(uint32_t i:indices)write32(out,i);if(!out)throw runtime_error("Cannot write 3D mesh");
 ofstream report(filesystem::path(argv[2])/"index.json");report<<"{\"version\":1,\"cell_metres\":"<<cell<<",\"source_triangles\":"<<source<<",\"vertices\":"<<vertices.size()<<",\"triangles\":"<<indices.size()/3<<",\"meshes\":"<<meshes<<"}";if(!report)throw runtime_error("Cannot write 3D index");return 0;
}catch(const exception& e){cerr<<e.what()<<'\n';return 1;}}

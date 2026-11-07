// Static read-only grouping of actual mesh spaces using local authored biome slots.
#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdlib>
#include <fstream>
#include <iostream>
#include <string>
#include <unordered_map>
#include <vector>
using namespace std;
struct Seed {float x,y,z;uint8_t group;};
static int64_t key(int x,int y,int z) { return ((int64_t)(x+4096)<<40)|((int64_t)(y+4096)<<20)|(z+4096); }
template<class T> vector<T> read(const string &path){ifstream f(path,ios::binary|ios::ate);auto n=f.tellg();if(n<0)throw runtime_error(path);vector<T> v(n/sizeof(T));f.seekg(0);f.read((char*)v.data(),n);return v;}
template<class T> void write(const string &path,const vector<T>&v){ofstream f(path,ios::binary);f.write((char*)v.data(),v.size()*sizeof(T));}
int main(int argc,char**argv){
 if(argc!=4)return 2;string base=argv[1];bool generic=getenv("ATLAS_CAVE_GROUPING") && string(getenv("ATLAS_CAVE_GROUPING"))=="generic";
 unordered_map<unsigned,int> labels;ifstream l(argv[2]);unsigned id;int group;while(l>>id>>group)labels[id]=group;
 unordered_map<int64_t,int> batches;ifstream b(argv[3]);int x,y,z;while(b>>x>>y>>z>>group)batches[key(x,y,z)]=group;
 unordered_map<int64_t,vector<Seed>> bins;
 auto bytes=read<uint8_t>(base+"/slots.bin");
 for(size_t p=0;p<bytes.size();p+=28){float xyz[3];uint32_t biome;float density;copy(bytes.begin()+p,bytes.begin()+p+12,(uint8_t*)xyz);copy(bytes.begin()+p+12,bytes.begin()+p+16,(uint8_t*)&biome);copy(bytes.begin()+p+20,bytes.begin()+p+24,(uint8_t*)&density);auto g=labels[biome];if(!g||density<=0)continue;bins[key(floor(xyz[0]/32),floor(xyz[1]/32),floor(xyz[2]/32))].push_back({xyz[0],xyz[1],xyz[2],(uint8_t)g});}
 auto offsets=read<uint32_t>(base+"/cave-interval-offsets.bin");auto pairs=read<float>(base+"/cave-intervals.bin");auto surface=read<float>(base+"/depth-surface.bin");
 vector<uint8_t> groups(pairs.size()/2,0),surfacegroups(surface.size(),0);vector<float> ceilings(surface.size(),NAN);
 auto nearest=[&](float wx,float wy,float wz,int only,float radius){int bx=floor(wx/32),by=floor(wy/32),bz=floor(wz/32);float distance=radius*radius;int selected=0;float ceiling=wy;
  for(int dz=-2;dz<=2;dz++)for(int dy=-2;dy<=2;dy++)for(int dx=-2;dx<=2;dx++){
   auto found=bins.find(key(bx+dx,by+dy,bz+dz));if(found==bins.end())continue;
   for(auto seed:found->second){if(only && seed.group!=only)continue;float dd=(seed.x-wx)*(seed.x-wx)+(seed.y-wy)*(seed.y-wy)+(seed.z-wz)*(seed.z-wz);
    if((only||generic) && (seed.x-wx)*(seed.x-wx)+(seed.z-wz)*(seed.z-wz)<=radius*radius)ceiling=max(ceiling,seed.y+4);
    if(dd<distance){distance=dd;selected=seed.group;}
   }
  }return pair<int,float>{selected,ceiling};
 };
 const int width=(int)sqrt((double)surface.size());
 if((size_t)width*width!=surface.size() || offsets.size()!=surface.size()+1)throw runtime_error("Mismatched terrain dimensions");
 const float pixelMetres=4096.0f/width;
 for(int iz=0;iz<width;iz++)for(int ix=0;ix<width;ix++){int i=iz*width+ix;float wx=-2048+(ix+.5f)*pixelMetres,wz=-2048+(iz+.5f)*pixelMetres;
  for(uint32_t j=offsets[i];j<offsets[i+1];j++){
   float h=pairs[j*2],top=pairs[j*2+1];int batch=batches[key(floor((wx+2048)/160),floor((h+3040.1)/160),floor((wz+2048)/160))];
   if(batch==255)continue;
   groups[j]=batch==1?1:nearest(wx,h+2,wz,0,48).first;
  }
  if(isfinite(surface[i])){auto open=nearest(wx,surface[i]+2,wz,generic?0:2,32);if(open.first){surfacegroups[i]=generic?open.first:2;ceilings[i]=open.second;}}
 }
 write(base+"/small-cave-groups.bin",groups);write(base+"/small-cave-surface-groups.bin",surfacegroups);write(base+"/small-cave-surface-ceilings.bin",ceilings);
 cerr<<"Grouped "<<groups.size()<<" mesh intervals from "<<bins.size()<<" authored slot cells\n";
}

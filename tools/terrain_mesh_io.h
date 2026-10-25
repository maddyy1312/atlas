// Shared bounded binary reader for original world-space terrain triangles.
// Read a block per I/O call instead of issuing one stream operation per triangle.
#pragma once
#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <string>
#include <stdexcept>
#include <vector>
template<class Consumer> void read_terrain_triangles(const std::string& path, Consumer consume) {
 std::ifstream input(path,std::ios::binary); unsigned char header[16];
 if(!input.read(reinterpret_cast<char*>(header),16)||std::memcmp(header,"ATLASM01",8))throw std::runtime_error("Invalid terrain stream: "+path);
 uint64_t count=0;for(int i=0;i<8;i++)count|=uint64_t(header[8+i])<<(8*i);
 if(count>(UINT64_MAX-16)/48||std::filesystem::file_size(path)!=16+count*48)throw std::runtime_error("Truncated terrain stream: "+path);
 std::vector<unsigned char> block(4096*48);uint32_t endian=1;bool little=*reinterpret_cast<unsigned char*>(&endian)==1;
 while(count){size_t records=std::min<uint64_t>(count,4096),bytes=records*48;
  if(!input.read(reinterpret_cast<char*>(block.data()),bytes))throw std::runtime_error("Truncated terrain triangles: "+path);
  for(size_t i=0;i<records;i++){
   float values[12];const auto* p=block.data()+i*48;
   if(little)std::memcpy(values,p,48);
   else for(int j=0;j<12;j++){uint32_t bits=uint32_t(p[j*4])|uint32_t(p[j*4+1])<<8|uint32_t(p[j*4+2])<<16|uint32_t(p[j*4+3])<<24;std::memcpy(&values[j],&bits,4);}
   for(float value:values)if(!std::isfinite(value))throw std::runtime_error("Non-finite terrain triangle: "+path);
   consume(values);
  }
  count-=records;
 }
}
// OBJ numeric fields are ASCII and need neither per-line streams nor token strings.
// strtod preserves the previous double-precision parsing and accepts exponents.
inline double terrain_number(const char*& p){char* end=nullptr;double value=std::strtod(p,&end);if(end==p||!std::isfinite(value))throw std::runtime_error("Invalid OBJ number");p=end;return value;}
inline int terrain_index(const char*& p){while(*p==' '||*p=='\t')p++;char* end=nullptr;long value=std::strtol(p,&end,10);if(end==p||value<=0||value>INT32_MAX)throw std::runtime_error("Invalid OBJ index");p=end;return int(value)-1;}
inline void terrain_token_end(const char*& p){while(*p&&*p!=' '&&*p!='\t')p++;}

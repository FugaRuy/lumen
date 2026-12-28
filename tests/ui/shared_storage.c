// a phone's shared storage: no rights can be given to a file, and it's another disk than the cache
#define _GNU_SOURCE
#include <errno.h>
#include <string.h>
#include <stdio.h>
#include <unistd.h>
#include <dlfcn.h>
#include <sys/stat.h>
static int shared(int fd){ char p[64], b[4096]; snprintf(p,64,"/proc/self/fd/%d",fd); ssize_t n=readlink(p,b,4095); if(n<0) return 0; b[n]=0; return strncmp(b,"/tmp/smedia",11)==0; }
int fchmod(int fd, mode_t m){ if(shared(fd)){ errno=EPERM; return -1; } return ((int(*)(int,mode_t))dlsym(RTLD_NEXT,"fchmod"))(fd,m); }
int chmod(const char*p, mode_t m){ if(!strncmp(p,"/tmp/smedia",11)){ errno=EPERM; return -1; } return ((int(*)(const char*,mode_t))dlsym(RTLD_NEXT,"chmod"))(p,m); }
int rename(const char*a,const char*b){ int x=!strncmp(a,"/tmp/smedia",11), y=!strncmp(b,"/tmp/smedia",11); if(x!=y){ errno=EXDEV; return -1; } return ((int(*)(const char*,const char*))dlsym(RTLD_NEXT,"rename"))(a,b); }

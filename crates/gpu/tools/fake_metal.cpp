// A pretend Mac for one purpose: to run `src/metal.rs` on Linux x86-64 and see
// that it sends the right messages in the right order with the right types. It
// knows only the methods we use, stops at any other, and runs kernels as the
// clang device does. It says nothing about Apple's compiler or GPU.
//
//   sh crates/gpu/tools/fake_metal.sh check --on metal --effort 0.02
#include <cstdarg>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <dlfcn.h>
#include <string>
#include <vector>

struct Size { size_t w, h, d; };
struct Object { std::string kind; int held = 1; std::string text; long math = -1, functions = -1; std::vector<unsigned> words; void* run = nullptr; std::vector<Object*> bound = std::vector<Object*>(31); Object* pipeline = nullptr; size_t items = 0; int state = 0; };
// Returned in rax and xmm0 both, so callers expecting either find it.
struct Answer { void* p; double d; };
static int pools = 0;

[[noreturn]] static void stop(const char* why, const char* what) { fprintf(stderr, "fake Metal: %s: %s\n", why, what); abort(); }
static void need(bool ok, const char* why) { if (!ok) stop("misuse", why); }
static Object* make(const char* kind, std::string text = "") { auto* o = new Object; o->kind = kind; o->text = text; return o; }

extern "C" {
void* sel_registerName(const char* n) { return strdup(n); }
void* objc_getClass(const char* n) { return make("class", n); }
void* objc_autoreleasePoolPush() { return (void*)(long)++pools; }
void objc_autoreleasePoolPop(void* p) { need((long)p == pools--, "pools popped out of order"); }
void* MTLCreateSystemDefaultDevice() { return make("device"); }

Answer objc_msgSend(void* to, const char* sel, ...) {
    need(to != nullptr, sel);
    auto* o = (Object*)to;
    std::string is = o->kind + " " + sel;
    va_list a; va_start(a, sel);
    auto id = [&] { return va_arg(a, Object*); };
    auto n = [&] { return va_arg(a, long); };
    Answer r{nullptr, 0};
    need(o->held > 0, "message to something released");
    if (is == "device newCommandQueue") r.p = make("queue");
    else if (is == "device name") r.p = make("string", "a pretend Mac");
    else if (is == "device recommendedMaxWorkingSetSize") r.p = (void*)36000000000l;
    else if (is == "device supportsFamily:") r.p = (void*)(long)(n() <= 1010);
    else if (is == "class stringWithUTF8String:") { need(o->text == "NSString", "a string class"); need(pools > 0, "autoreleased with no pool"); r.p = make("string", va_arg(a, const char*)); }
    else if (is == "string UTF8String") r.p = (void*)o->text.c_str();
    else if (is == "class alloc") { need(o->text == "MTLCompileOptions", "an options class"); r.p = make("options"); }
    else if (is == "options init") r.p = o;
    else if (is == "options respondsToSelector:") r.p = (void*)(long)(std::string(va_arg(a, const char*)) == "setMathMode:");
    else if (is == "options setMathMode:") o->math = n();
    else if (is == "options setMathFloatingPointFunctions:") o->functions = n();
    else if (is == "device newLibraryWithSource:options:error:") {
        auto *source = id(), *options = id(); id();
        need(source->kind == "string" && options->kind == "options", "source and options");
        bool exact = options->math == 0 && options->functions == 1;
        need(exact || (options->math == 2 && options->functions == 0), "one of two ways to do math");
        std::string dir = "/tmp/fake-metal-" + std::to_string(rand()) + std::to_string(getpid()), text = source->text;
        size_t buffers = 0, at = text.find("kernel void"), end = text.find("{", at);
        std::string call;
        for (size_t i = at; (i = text.find("[[buffer(", i)) < end; i++) {
            size_t from = text.rfind("device", i);
            call += "(" + std::string(text.substr(from, i - from).find("float") != std::string::npos ? "float" : "uint") + "*)b[" + std::to_string(buffers++) + "], ";
        }
        size_t name = at + 12;
        text += "\nextern \"C\" void run(uint* const* b, uint n) {\n#pragma omp parallel for schedule(dynamic, 64)\nfor (uint i = 0; i < n; i++) " + text.substr(name, text.find("(", name) - name) + "(" + call + "i); }\n";
        need(system(("mkdir -p " + dir + " && cp $FAKE_METAL_HEADER " + dir + "/metal_stdlib").c_str()) == 0, "a folder");
        FILE* f = fopen((dir + "/k.cpp").c_str(), "w"); fputs(text.c_str(), f); fclose(f);
        std::string flags = exact ? "-ffp-contract=off" : "-ffast-math";
        if (system(("clang++ -std=c++17 -O2 -march=native -fno-strict-aliasing -shared -fPIC -w " + flags + " -I" + dir + " " + dir + "/k.cpp -o " + dir + "/k.so").c_str()) == 0) { auto* l = make("library", source->text); l->run = dlsym(dlopen((dir + "/k.so").c_str(), RTLD_NOW), "run"); need(l->run != nullptr, "a kernel"); r.p = l; }
    }
    else if (is == "library newFunctionWithName:") { auto* s = id(); need(o->text.find("kernel void " + s->text + "(") != std::string::npos, "a kernel of that name"); auto* f = make("function"); f->run = o->run; r.p = f; }
    else if (is == "device newComputePipelineStateWithFunction:error:") { auto* f = id(); need(f && f->kind == "function", "a function"); auto* p = make("pipeline"); p->run = f->run; r.p = p; }
    else if (is == "pipeline maxTotalThreadsPerThreadgroup") r.p = (void*)1024l;
    else if (is == "device newBufferWithLength:options:") { long bytes = n(); need(bytes > 0 && n() == 0, "bytes, shared"); auto* b = make("buffer"); b->words.resize(bytes / 4); r.p = b; }
    else if (is == "buffer contents") r.p = o->words.data();
    else if (is == "queue commandBuffer") { need(pools > 0, "autoreleased with no pool"); r.p = make("command"); }
    else if (is == "command computeCommandEncoder") { auto* e = make("encoder"); o->pipeline = e; r.p = e; }
    else if (is == "encoder setComputePipelineState:") { o->pipeline = id(); need(o->pipeline->kind == "pipeline", "a pipeline"); }
    else if (is == "encoder setBuffer:offset:atIndex:") { auto* b = id(); need(n() == 0, "no offset"); long i = n(); need(b->kind == "buffer" && i < 31, "a buffer"); o->bound[i] = b; }
    else if (is == "encoder dispatchThreads:threadsPerThreadgroup:") { Size s = va_arg(a, Size), g = va_arg(a, Size); need(s.h == 1 && s.d == 1 && g.w >= 1 && g.w <= 1024 && g.h == 1 && g.d == 1, "a line of threads"); o->items = s.w; }
    else if (is == "encoder endEncoding") { need(o->items > 0, "something to run"); o->state = 1; }
    else if (is == "command commit") {
        auto* e = o->pipeline; need(e && e->state == 1, "an encoder that ended");
        std::vector<unsigned*> b; for (auto* x : e->bound) b.push_back(x ? x->words.data() : nullptr);
        ((void (*)(unsigned* const*, unsigned))e->pipeline->run)(b.data(), e->items); o->state = 3;
    }
    else if (is == "command waitUntilCompleted") { need(o->state == 3, "a wait after a commit"); o->state = 4; }
    else if (is == "command status") r.p = (void*)(long)o->state;
    else if (is == "command GPUStartTime") r.d = 100.0;
    else if (is == "command GPUEndTime") r.d = 100.25;
    else if (std::string(sel) == "release") { o->held--; if (o->kind == "buffer") std::vector<unsigned>().swap(o->words); }
    else stop("no such method", is.c_str());
    va_end(a);
    return r;
}
}

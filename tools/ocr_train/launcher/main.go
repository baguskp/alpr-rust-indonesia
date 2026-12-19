package main

import (
	"bufio"
	"bytes"
	"encoding/base64"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"html/template"
	"io"
	"net"
	"net/http"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"sync"
	"time"
)

var validDevices = map[string]bool{"cpu": true, "cuda": true, "rocm": true}

func parseDevice(value string) (string, error) {
	value = strings.ToLower(strings.TrimSpace(value))
	if !validDevices[value] {
		return "", fmt.Errorf("device tidak dikenal: %s", value)
	}
	return value, nil
}
func containsFold(value, needle string) bool {
	return strings.Contains(strings.ToLower(value), strings.ToLower(needle))
}
func deviceNotice(device, osName string) string {
	if device == "rocm" && osName == "windows" {
		return "AMD/ROCm di Windows belum didukung untuk training PaddleOCR; gunakan CPU atau Linux ROCm."
	}
	if device == "cuda" {
		return "Training akan memakai NVIDIA CUDA jika PaddlePaddle GPU dan driver tersedia."
	}
	if device == "rocm" {
		return "Training ROCm hanya berjalan bila PaddlePaddle ROCm kompatibel sudah terpasang."
	}
	return "Training berjalan dengan CPU."
}
func commandExists(name string) bool { _, err := exec.LookPath(name); return err == nil }
func defaultPython() string {
	if runtime.GOOS == "windows" {
		if p := `D:\alpr_ocr_venv\Scripts\python.exe`; fileExists(p) {
			return p
		}
		for _, p := range []string{os.Getenv("LOCALAPPDATA") + `\Programs\Python\Python312\python.exe`, `C:\Program Files\Python312\python.exe`} {
			if fileExists(p) {
				return p
			}
		}
	}
	return "python"
}

func usablePython(path string) bool {
	if fileExists(path) {
		return true
	}
	resolved, err := exec.LookPath(path)
	if err != nil {
		return false
	}
	return !strings.Contains(strings.ToLower(resolved), `\windowsapps\`)
}

func installPython() (string, error) {
	if runtime.GOOS != "windows" {
		return "", errors.New("Python belum terpasang; install Python 3.12 terlebih dahulu")
	}
	fmt.Println("Python tidak ditemukan. Menginstal Python 3.12 dengan winget...")
	cmd := exec.Command("winget", "install", "--id", "Python.Python.3.12", "--scope", "user", "--accept-package-agreements", "--accept-source-agreements")
	cmd.Stdout, cmd.Stderr = os.Stdout, os.Stderr
	if err := cmd.Run(); err != nil {
		return "", fmt.Errorf("instalasi Python gagal: %w", err)
	}
	for _, p := range []string{os.Getenv("LOCALAPPDATA") + `\Programs\Python\Python312\python.exe`, `C:\Program Files\Python312\python.exe`} {
		if fileExists(p) {
			return p, nil
		}
	}
	return "", errors.New("Python terinstal tetapi executable belum ditemukan; buka terminal baru lalu ulangi")
}

func ensureSetup(python, device, workdir, venv string) (string, error) {
	if fileExists(filepath.Join(venv, "Scripts", "python.exe")) {
		return filepath.Join(venv, "Scripts", "python.exe"), nil
	}
	setup := filepath.Join(executableDir(), "scripts", "setup.ps1")
	if !fileExists(setup) {
		return "", errors.New("setup.ps1 tidak ditemukan di paket trainer")
	}
	fmt.Println("Environment trainer belum ada. Menjalankan setup otomatis; proses pertama dapat lama...")
	cmd := exec.Command("powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", setup, "-WorkDir", workdir, "-VenvDir", venv, "-Device", device, "-PythonPath", python)
	cmd.Stdout, cmd.Stderr = os.Stdout, os.Stderr
	if err := cmd.Run(); err != nil {
		return "", fmt.Errorf("setup trainer gagal: %w", err)
	}
	result := filepath.Join(venv, "Scripts", "python.exe")
	if !fileExists(result) {
		return "", errors.New("setup selesai tetapi Python environment tidak ditemukan")
	}
	return result, nil
}
func executableDir() string {
	path, err := os.Executable()
	if err != nil {
		return "."
	}
	return filepath.Dir(path)
}

func defaultTrainer() string {
	candidates := []string{
		filepath.Join(executableDir(), "trainer_server.py"),
		"trainer_server.py",
		"tools/ocr_train/trainer_server.py",
	}
	for _, p := range candidates {
		if fileExists(p) {
			return p
		}
	}
	return filepath.Join(executableDir(), "trainer_server.py")
}
func fileExists(path string) bool { _, err := os.Stat(path); return err == nil }
func detectedDevices() []string {
	devices := []string{"cpu"}
	if commandExists("nvidia-smi") {
		devices = append(devices, "cuda")
	}
	if runtime.GOOS != "windows" && commandExists("rocminfo") {
		devices = append(devices, "rocm")
	}
	return devices
}
func chooseDevice(requested string) (string, error) {
	if requested != "" {
		return parseDevice(requested)
	}
	devices := detectedDevices()
	fmt.Println("Pilih perangkat training:")
	for i, d := range devices {
		fmt.Printf("  %d. %s — %s\n", i+1, strings.ToUpper(d), deviceNotice(d, runtime.GOOS))
	}
	fmt.Print("Pilihan [1]: ")
	input, _ := bufio.NewReader(os.Stdin).ReadString('\n')
	input = strings.TrimSpace(input)
	if input == "" {
		input = "1"
	}
	var index int
	if _, err := fmt.Sscanf(input, "%d", &index); err != nil || index < 1 || index > len(devices) {
		return "", errors.New("pilihan device tidak valid")
	}
	return devices[index-1], nil
}

type app struct {
	trainerURL, backendURL, token string
	client                        *http.Client
	mu                            sync.RWMutex
}

const page = `<!doctype html><html lang="id"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>ALPR OCR Trainer</title><style>body{font:15px system-ui;max-width:900px;margin:30px auto;padding:0 16px;background:#f6f7f9;color:#17202a}section{background:white;border:1px solid #ddd;border-radius:10px;padding:18px;margin:12px 0}input,button{padding:9px;border:1px solid #bbb;border-radius:6px;margin:4px}button{cursor:pointer;background:#1261a0;color:white;border:0}.grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(190px,1fr));gap:8px}.muted{color:#667}.danger{color:#b42318}pre{background:#111;color:#ddd;padding:10px;overflow:auto;min-height:80px}</style></head><body><h1>ALPR OCR Trainer</h1><p class="muted">Training, monitoring, dan upload ONNX berjalan dari PC ini.</p><section><h2>Status training</h2><div id="status">Memuat...</div><button onclick="post('/local/start')">Mulai training</button><button onclick="post('/local/stop')">Hentikan</button><button onclick="post('/local/export')">Export ONNX</button><pre id="log"></pre></section><section><h2>Login server ALPR</h2><input id="url" placeholder="URL backend" value="http://localhost:8888" size="28"><input id="user" placeholder="Username"><input id="pass" type="password" placeholder="Password"><button onclick="login()">Login</button><span id="loginState"></span></section><section><h2>Upload model hasil training</h2><input id="onnx" type="file" accept=".onnx"><input id="dict" type="file" accept=".txt"><button onclick="upload()">Validasi dan pasang ONNX</button><p id="result" class="muted"></p></section><script>async function get(){let r=await fetch('/local/status');let s=await r.json();document.querySelector('#status').innerHTML='state: <b>'+s.state+'</b> · device: <b>'+(s.device||'—')+'</b> · epoch: '+(s.epoch||0)+'/'+(s.epoch_total||0)+' · acc: '+(s.acc??'—')+' · loss: '+(s.loss??'—');document.querySelector('#log').textContent=(s.log_tail||[]).join('\n')}async function post(p){let r=await fetch(p,{method:'POST'});document.querySelector('#result').textContent=(await r.json()).message||r.status;get()}async function login(){let r=await fetch('/local/login',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({url:document.querySelector('#url').value,username:document.querySelector('#user').value,password:document.querySelector('#pass').value})});let x=await r.json();document.querySelector('#loginState').textContent=x.ok?' Login berhasil':' '+(x.error||'Login gagal')}async function upload(){let o=document.querySelector('#onnx').files[0],d=document.querySelector('#dict').files[0];if(!o||!d){alert('Pilih ONNX dan dictionary');return}let f=new FormData();f.append('onnx',o);f.append('dict',d);let r=await fetch('/local/upload',{method:'POST',body:f});let x=await r.json();document.querySelector('#result').textContent=x.message||x.error||r.status}setInterval(get,2000);get()</script></body></html>`

func (a *app) trainer(path string, method string) (*http.Response, error) {
	return a.client.Do(&http.Request{Method: method, URL: mustURL(a.trainerURL + path)})
}
func mustURL(s string) *url.URL { u, _ := url.Parse(s); return u }

func (a *app) status(w http.ResponseWriter, r *http.Request) {
	resp, err := a.trainer("/status", "GET")
	if err != nil {
		http.Error(w, err.Error(), 502)
		return
	}
	defer resp.Body.Close()
	w.Header().Set("Content-Type", "application/json")
	io.Copy(w, resp.Body)
}
func (a *app) trainerAction(w http.ResponseWriter, r *http.Request) {
	path := strings.TrimPrefix(r.URL.Path, "/local")
	resp, err := a.trainer(path, "POST")
	if err != nil {
		http.Error(w, err.Error(), 502)
		return
	}
	defer resp.Body.Close()
	w.Header().Set("Content-Type", "application/json")
	io.Copy(w, resp.Body)
}
func (a *app) login(w http.ResponseWriter, r *http.Request) {
	var p struct{ URL, Username, Password string }
	if json.NewDecoder(r.Body).Decode(&p) != nil || p.URL == "" {
		http.Error(w, `{"error":"data login tidak lengkap"}`, 400)
		return
	}
	body, _ := json.Marshal(map[string]string{"username": p.Username, "password": p.Password})
	req, _ := http.NewRequest("POST", strings.TrimRight(p.URL, "/")+"/api/auth/login", bytes.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	resp, err := a.client.Do(req)
	if err != nil {
		http.Error(w, `{"error":"server ALPR tidak dapat dihubungi"}`, 502)
		return
	}
	defer resp.Body.Close()
	var out map[string]any
	json.NewDecoder(resp.Body).Decode(&out)
	if resp.StatusCode >= 300 {
		w.WriteHeader(resp.StatusCode)
		json.NewEncoder(w).Encode(out)
		return
	}
	if token, ok := out["token"].(string); ok {
		a.mu.Lock()
		a.backendURL, a.token = strings.TrimRight(p.URL, "/"), token
		a.mu.Unlock()
	}
	json.NewEncoder(w).Encode(map[string]any{"ok": true})
}
func (a *app) upload(w http.ResponseWriter, r *http.Request) {
	if r.ParseMultipartForm(30<<20) != nil {
		http.Error(w, `{"error":"form upload tidak valid"}`, 400)
		return
	}
	onnx, oh, err := r.FormFile("onnx")
	if err != nil {
		http.Error(w, `{"error":"file ONNX wajib dipilih"}`, 400)
		return
	}
	defer onnx.Close()
	data, err := io.ReadAll(io.LimitReader(onnx, 26<<20))
	if err != nil || len(data) < 1_000_000 || filepath.Ext(oh.Filename) != ".onnx" {
		http.Error(w, `{"error":"ONNX tidak valid atau terlalu kecil"}`, 400)
		return
	}
	df, _, err := r.FormFile("dict")
	if err != nil {
		http.Error(w, `{"error":"dictionary wajib dipilih"}`, 400)
		return
	}
	defer df.Close()
	dict, _ := io.ReadAll(io.LimitReader(df, 64<<10))
	a.mu.RLock()
	base, token := a.backendURL, a.token
	a.mu.RUnlock()
	if base == "" || token == "" {
		http.Error(w, `{"error":"login ke server ALPR terlebih dahulu"}`, 401)
		return
	}
	payload, _ := json.Marshal(map[string]string{"onnx_base64": base64.StdEncoding.EncodeToString(data), "dict": string(dict)})
	req, _ := http.NewRequest("POST", base+"/api/ocr-train/upload-model", bytes.NewReader(payload))
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Authorization", "Bearer "+token)
	resp, err := a.client.Do(req)
	if err != nil {
		http.Error(w, `{"error":"upload gagal"}`, 502)
		return
	}
	defer resp.Body.Close()
	w.WriteHeader(resp.StatusCode)
	io.Copy(w, resp.Body)
}
func (a *app) serve() {
	http.HandleFunc("/", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		template.Must(template.New("page").Parse(page)).Execute(w, nil)
	})
	http.HandleFunc("/local/status", a.status)
	http.HandleFunc("/local/login", a.login)
	http.HandleFunc("/local/upload", a.upload)
	for _, p := range []string{"/local/start", "/local/stop", "/local/export"} {
		http.HandleFunc(p, a.trainerAction)
	}
}

func main() {
	deviceFlag := flag.String("device", "", "cpu, cuda, atau rocm")
	python := flag.String("python", defaultPython(), "path Python/venv executable")
	trainer := flag.String("trainer", defaultTrainer(), "path trainer_server.py")
	workdir := flag.String("workdir", "D:/alpr_ocr_work", "folder kerja trainer")
	venv := flag.String("venv", "D:/alpr_ocr_venv", "folder Python environment trainer")
	port := flag.Int("port", 8890, "port web lokal")
	flag.Parse()
	device, err := chooseDevice(*deviceFlag)
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(2)
	}
	fmt.Println(deviceNotice(device, runtime.GOOS))
	pythonPath := *python
	if !usablePython(pythonPath) {
		pythonPath, err = installPython()
		if err != nil {
			fmt.Fprintln(os.Stderr, err)
			pauseOnError()
			os.Exit(1)
		}
	}
	pythonPath, err = ensureSetup(pythonPath, device, *workdir, *venv)
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		pauseOnError()
		os.Exit(1)
	}
	trainerPort := *port + 1
	trainerArgs := []string{*trainer, "--workdir", *workdir, "--port", fmt.Sprint(trainerPort), "--no-autostart"}
	cmd := exec.Command(pythonPath, trainerArgs...)
	cmd.Env = append(os.Environ(), "TRAINER_DEVICE="+device)
	cmd.Stdout = os.Stdout
	cmd.Stderr = os.Stderr
	if err := cmd.Start(); err != nil {
		fmt.Fprintln(os.Stderr, err)
		pauseOnError()
		os.Exit(1)
	}
	defer cmd.Process.Kill()
	a := &app{trainerURL: fmt.Sprintf("http://127.0.0.1:%d", trainerPort), client: &http.Client{}}
	a.serve()
	url := fmt.Sprintf("http://127.0.0.1:%d", *port)
	listener, err := net.Listen("tcp", fmt.Sprintf("127.0.0.1:%d", *port))
	if err != nil {
		fmt.Fprintf(os.Stderr, "port web %d tidak tersedia: %v\n", *port, err)
		pauseOnError()
		os.Exit(1)
	}
	server := &http.Server{Handler: nil}
	go func() { _ = server.Serve(listener) }()
	fmt.Println("Web trainer:", url)
	if !waitFor(url) {
		fmt.Fprintln(os.Stderr, "web trainer tidak merespons")
		pauseOnError()
		os.Exit(1)
	}
	openBrowser(url)
	if err := cmd.Wait(); err != nil {
		fmt.Fprintln(os.Stderr, "trainer Python berhenti:", err)
		pauseOnError()
	}
}
func waitFor(url string) bool {
	client := &http.Client{Timeout: 500 * time.Millisecond}
	for i := 0; i < 30; i++ {
		resp, err := client.Get(url)
		if err == nil {
			resp.Body.Close()
			return true
		}
		time.Sleep(200 * time.Millisecond)
	}
	return false
}

func pauseOnError() {
	if runtime.GOOS == "windows" {
		fmt.Print("\nTekan Enter untuk menutup...")
		_, _ = bufio.NewReader(os.Stdin).ReadString('\n')
	}
}

func openBrowser(url string) {
	var c *exec.Cmd
	switch runtime.GOOS {
	case "windows":
		c = exec.Command("rundll32", "url.dll,FileProtocolHandler", url)
	case "darwin":
		c = exec.Command("open", url)
	default:
		c = exec.Command("xdg-open", url)
	}
	_ = c.Start()
}

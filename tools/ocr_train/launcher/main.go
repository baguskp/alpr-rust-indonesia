package main

import (
	"bufio"
	"errors"
	"flag"
	"fmt"
	"os"
	"os/exec"
	"runtime"
	"strings"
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

func commandExists(name string) bool {
	_, err := exec.LookPath(name)
	return err == nil
}

func defaultPython() string {
	if runtime.GOOS == "windows" {
		candidate := `D:\alpr_ocr_venv\Scripts\python.exe`
		if _, err := os.Stat(candidate); err == nil {
			return candidate
		}
	}
	return "python"
}

func defaultTrainer() string {
	for _, candidate := range []string{"trainer_server.py", "tools/ocr_train/trainer_server.py"} {
		if _, err := os.Stat(candidate); err == nil {
			return candidate
		}
	}
	return "trainer_server.py"
}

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
	for i, device := range devices {
		fmt.Printf("  %d. %s — %s\n", i+1, strings.ToUpper(device), deviceNotice(device, runtime.GOOS))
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

func main() {
	deviceFlag := flag.String("device", "", "cpu, cuda, atau rocm")
	python := flag.String("python", defaultPython(), "path Python/venv executable")
	trainer := flag.String("trainer", defaultTrainer(), "path trainer_server.py")
	workdir := flag.String("workdir", "D:/alpr_ocr_work", "folder kerja trainer")
	port := flag.Int("port", 8890, "port trainer status")
	dashboard := flag.String("dashboard", "http://localhost:8888", "URL dashboard ALPR untuk memantau status")
	token := flag.String("token", "", "token trainer; sebaiknya via environment OCR_TRAINER_TOKEN")
	flag.Parse()

	device, err := chooseDevice(*deviceFlag)
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(2)
	}
	fmt.Println(deviceNotice(device, runtime.GOOS))

	args := []string{*trainer, "--workdir", *workdir, "--port", fmt.Sprint(*port), "--no-autostart"}
	if *token != "" {
		args = append(args, "--token", *token)
	}
	cmd := exec.Command(*python, args...)
	cmd.Env = append(os.Environ(), "TRAINER_DEVICE="+device)
	cmd.Stdout = os.Stdout
	cmd.Stderr = os.Stderr
	if err := cmd.Start(); err != nil {
		fmt.Fprintf(os.Stderr, "gagal menjalankan trainer: %v\n", err)
		os.Exit(1)
	}
	defer cmd.Process.Kill()

	url := fmt.Sprintf("http://127.0.0.1:%d", *port)
	fmt.Printf("Trainer API berjalan di %s\nDashboard dibuka di %s\n", url, *dashboard)
	openBrowser(*dashboard)
	if err := cmd.Wait(); err != nil {
		fmt.Fprintf(os.Stderr, "trainer berhenti: %v\n", err)
	}
}

func openBrowser(url string) {
	var cmd *exec.Cmd
	switch runtime.GOOS {
	case "windows":
		cmd = exec.Command("rundll32", "url.dll,FileProtocolHandler", url)
	case "darwin":
		cmd = exec.Command("open", url)
	default:
		cmd = exec.Command("xdg-open", url)
	}
	_ = cmd.Start()
}

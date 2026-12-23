// 浮窗安装包中转：国内访问 GitHub 时通时断，由海外服务器从 GitHub 拉最新版再发出。
// 安装脚本里的 __BASE_URL__ 换成请求的域名，仓库里不写死中转地址。
package main

import (
	"fmt"
	"io"
	"log"
	"net/http"
	"strings"
	"sync"
	"time"
)

const widgetRepo = "https://github.com/ManicEuphoria/codex-quota-widget"

// 只中转这几个文件；安装脚本取 main 分支，程序取最新 Release
var widgetFiles = map[string]string{
	"install.ps1":                     "https://raw.githubusercontent.com/ManicEuphoria/codex-quota-widget/main/install.ps1",
	"install.sh":                      "https://raw.githubusercontent.com/ManicEuphoria/codex-quota-widget/main/install.sh",
	"ny-quota-widget-windows-x64.exe": widgetRepo + "/releases/latest/download/ny-quota-widget-windows-x64.exe",
	"ny-quota-widget-macos.tar.gz":    widgetRepo + "/releases/latest/download/ny-quota-widget-macos.tar.gz",
}

// 发版后最多 10 分钟生效
const widgetTTL = 10 * time.Minute

type widgetFile struct {
	body []byte
	at   time.Time
}

var (
	widgetMu    sync.Mutex
	widgetCache = map[string]widgetFile{}
	widgetHTTP  = &http.Client{Timeout: 90 * time.Second}
)

func widgetHandler(w http.ResponseWriter, r *http.Request) {
	name := strings.TrimPrefix(r.URL.Path, "/v1/ny/widget/")
	src, ok := widgetFiles[name]
	if !ok || r.Method != http.MethodGet {
		http.NotFound(w, r)
		return
	}
	body, err := widgetFetch(name, src)
	if err != nil {
		log.Printf("拉取 %s 失败: %v", name, err)
		http.Error(w, "upstream unavailable", http.StatusBadGateway)
		return
	}
	if strings.HasSuffix(name, ".ps1") || strings.HasSuffix(name, ".sh") {
		w.Header().Set("Content-Type", "text/plain; charset=utf-8")
		body = []byte(strings.ReplaceAll(string(body), "__BASE_URL__", "https://"+r.Host))
	} else {
		w.Header().Set("Content-Type", "application/octet-stream")
	}
	w.Header().Set("Cache-Control", "public, max-age=300")
	w.Write(body)
}

// 访问量很小，下载期间直接持锁，不做并发合并
func widgetFetch(name, src string) ([]byte, error) {
	widgetMu.Lock()
	defer widgetMu.Unlock()
	cached, ok := widgetCache[name]
	if ok && time.Since(cached.at) < widgetTTL {
		return cached.body, nil
	}
	body, err := widgetDownload(src)
	if err != nil {
		if ok {
			return cached.body, nil // GitHub 暂时不可用时继续发旧版本
		}
		return nil, err
	}
	widgetCache[name] = widgetFile{body: body, at: time.Now()}
	return body, nil
}

func widgetDownload(src string) ([]byte, error) {
	resp, err := widgetHTTP.Get(src)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("HTTP %d", resp.StatusCode)
	}
	return io.ReadAll(io.LimitReader(resp.Body, 64<<20))
}

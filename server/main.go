// ny-quota：按 sub2api key 只读查询所在分组上游号的周额度，供桌面浮窗轮询。
package main

import (
	"context"
	"database/sql"
	"encoding/json"
	"flag"
	"fmt"
	"log"
	"net/http"
	"os"
	"strings"
	"time"

	_ "github.com/jackc/pgx/v5/stdlib"
	"gopkg.in/yaml.v3"
)

type dbConfig struct {
	Database struct {
		Host     string `yaml:"host"`
		Port     int    `yaml:"port"`
		User     string `yaml:"user"`
		Password string `yaml:"password"`
		DBName   string `yaml:"dbname"`
	} `yaml:"database"`
}

type usage struct {
	Group         string  `json:"group"`
	UsedPercent   float64 `json:"used_percent"`
	WindowMinutes int     `json:"window_minutes"`
	ResetAt       string  `json:"reset_at"`
	UpdatedAt     string  `json:"updated_at"`
}

// key → 分组 → 分组内的 OpenAI 号（目前每组只有一个号）→ 号上记录的周额度
const query = `
SELECT g.name,
       (a.extra->>'codex_7d_used_percent')::float8,
       COALESCE((a.extra->>'codex_7d_window_minutes')::int, 10080),
       a.extra->>'codex_7d_reset_at',
       COALESCE(a.extra->>'codex_usage_updated_at', '')
FROM api_keys k
JOIN groups g ON g.id = k.group_id AND g.deleted_at IS NULL
JOIN account_groups ag ON ag.group_id = g.id
JOIN accounts a ON a.id = ag.account_id AND a.deleted_at IS NULL AND a.platform = 'openai'
WHERE k.key = $1 AND k.deleted_at IS NULL AND k.status = 'active'
  AND a.extra ? 'codex_7d_used_percent' AND a.extra ? 'codex_7d_reset_at'
ORDER BY a.id
LIMIT 1`

func main() {
	configPath := flag.String("config", `C:\sub2api\data\config.yaml`, "sub2api 的 config.yaml")
	listen := flag.String("listen", "127.0.0.1:8091", "监听地址")
	flag.Parse()

	raw, err := os.ReadFile(*configPath)
	if err != nil {
		log.Fatalf("读取配置失败: %v", err)
	}
	var cfg dbConfig
	if err := yaml.Unmarshal(raw, &cfg); err != nil {
		log.Fatalf("解析配置失败: %v", err)
	}
	d := cfg.Database
	// 会话级只读：这个服务不会也不能写库
	dsn := fmt.Sprintf("host=%s port=%d user=%s password=%s dbname=%s sslmode=disable default_transaction_read_only=on application_name=ny-quota",
		d.Host, d.Port, d.User, d.Password, d.DBName)
	db, err := sql.Open("pgx", dsn)
	if err != nil {
		log.Fatalf("连接数据库失败: %v", err)
	}
	db.SetMaxOpenConns(2)
	db.SetMaxIdleConns(1)
	db.SetConnMaxIdleTime(5 * time.Minute)

	http.HandleFunc("/v1/ny/codex-usage", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		w.Header().Set("Cache-Control", "no-store")
		key, ok := strings.CutPrefix(r.Header.Get("Authorization"), "Bearer ")
		if r.Method != http.MethodGet || !ok || strings.TrimSpace(key) == "" {
			writeError(w, http.StatusUnauthorized, "invalid_key")
			return
		}
		ctx, cancel := context.WithTimeout(r.Context(), 3*time.Second)
		defer cancel()
		var u usage
		err := db.QueryRowContext(ctx, query, strings.TrimSpace(key)).Scan(&u.Group, &u.UsedPercent, &u.WindowMinutes, &u.ResetAt, &u.UpdatedAt)
		switch {
		case err == sql.ErrNoRows:
			// key 无效和分组暂无额度数据都落到这里，不区分，避免被用来探测 key
			writeError(w, http.StatusNotFound, "no_quota_data")
		case err != nil:
			log.Printf("查询失败: %v", err)
			writeError(w, http.StatusServiceUnavailable, "db_unavailable")
		default:
			json.NewEncoder(w).Encode(u)
		}
	})

	http.HandleFunc("/v1/ny/widget/", widgetHandler)

	log.Printf("ny-quota 监听 %s", *listen)
	log.Fatal(http.ListenAndServe(*listen, nil))
}

func writeError(w http.ResponseWriter, status int, code string) {
	w.WriteHeader(status)
	json.NewEncoder(w).Encode(map[string]string{"error": code})
}

// 이 컴퓨터의 Claude Code·Codex 에 hsm 의 MCP 서버를 등록하는 창(hsm/gui_mcp.py)
#pragma once

#include "backend.h"
#include "common.h"

#include <optional>

class QCheckBox;

class McpDialog : public QDialog {
public:
    explicit McpDialog(QWidget *parent);
    void found(const McpFound &f);
    void found(const QList<McpTarget> &targets);
    void doRegister();

    QList<QCheckBox *> checks;
    QLabel *result;
    QPushButton *go;

private:
    QString stateText(const McpTarget &t) const;
    std::optional<QStringList> command;
    QList<McpTarget> targets;
    QVBoxLayout *lay, *box;
    QLabel *where_;
};

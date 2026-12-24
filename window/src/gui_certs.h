// CA 만들기부터 인증서 발급, 이 컴퓨터의 신뢰 등록, 사이트 적용, 태블릿용 QR 까지 차례로 하는 창
#pragma once

#include "common.h"

class QCheckBox;
class QComboBox;

// 고르는 목록에 보일 인증서 한 줄: 이름, 만료일, 이름과 IP
QString certLine(const QJsonObject &cert);

class CertsDialog : public Form {
public:
    explicit CertsDialog(QWidget *parent);

private:
    struct Found {
        QJsonObject certs;
        QJsonArray sites;
    };
    void load();
    void fill(const Found &found);
    void request(const QString &name, const QJsonObject &args, const QString &done);
    void say(const QString &message, const QString &color);
    void add(const QString &command);  // ca_create | ca_add | cert_issue
    void forget(const QJsonObject &entry);
    void share();
    void syncLan();  // 고른 사이트의 다른 기기 접속 상태를 보임
    QVBoxLayout *step(const QString &title, const QString &help);
    QWidget *entry(const QJsonObject &e, const QString &text, QPushButton *action);

    QJsonObject data;
    QWidget *inner;
    QVBoxLayout *cas, *certs, *trust;
    QPushButton *issue, *apply, *qr;
    QComboBox *site, *cert;
    QCheckBox *lan;
    QLabel *note;
};

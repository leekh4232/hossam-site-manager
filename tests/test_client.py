import http.client

import pytest

from hsm import client


def test_timeout_means_manager_is_down(monkeypatch):
    """방화벽이 닫힌 포트를 시간 초과로 돌려줘도 꺼진 것으로 보아 다시 켤 수 있어야 함"""
    def connect(_self):
        raise TimeoutError

    monkeypatch.setattr(http.client.HTTPConnection, "connect", connect)
    assert client.is_up() is False
    with pytest.raises(ConnectionError):
        client.post("list")
